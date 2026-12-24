import { test, expect, type Locator, type Page } from '@playwright/test';
import {
    boot,
    burst,
    documentText,
    ENGINE_START,
    openTab,
    ribbonTool,
    settle,
} from './helpers/editor';
import {
    documentState,
    expectBackInText,
    input,
    modal,
    okOf,
    watchDocument,
} from './helpers/dialogs';
import { readZipEntry } from './helpers/docx';
import { crash } from './helpers/event-log';
import { saveFile } from './helpers/files';

/* Who gets the keys while a dialog is open, what is said when the engine
 * refuses or restarts, and a press on the ruler that moves nothing. */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

async function openText(page: Page, text: string): Promise<void> {
    await boot(page);
    const evt = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes: new TextEncoder().encode(text),
        format: 'plain_text',
        name: 'keys.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
    await watchDocument(page);
}

test('the keys stay in a dialog that has nothing to choose yet', async ({ page }) => {
    await openText(page, 'only line');
    const before = await documentState(page);
    await (await ribbonTool(page, 'References', 'Table of Figures')).click();
    await expect(modal(page)).toContainText('No captions yet');
    await page.keyboard.type('lost');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Backspace');
    expect(await documentState(page)).toEqual(before);
    /* Where Enter opens a list, the first Escape closes that. */
    await page.keyboard.press('Escape');
    if (await modal(page).isVisible()) await page.keyboard.press('Escape');
    await expectBackInText(page);
    expect(await documentText(page)).toBe('only line');
});

test('a caption is still inserted when the editor restarts under its dialog', async ({ page }) => {
    test.setTimeout(90_000);
    await openText(page, 'a line');
    await (await ribbonTool(page, 'References', 'Caption')).click();
    await expect(modal(page)).toBeVisible();
    await crash(page);
    await expect(modal(page)).toBeVisible();
    const text = modal(page).getByRole('textbox', { name: 'Caption' });
    await text.fill('after it');
    await text.press('Enter');
    await expectBackInText(page);
    expect(await documentText(page)).toMatch(/^a line\nFigure 1.? ?after it$/);
});

test('a restart in the middle of "Create a style" is said, and the next Enter creates it', async ({
    page,
}) => {
    test.setTimeout(240_000);
    await openText(page, 'a line');
    await openTab(page, 'Home');
    await page.locator('.nge-styles__trigger').click();
    await page.getByRole('menuitem', { name: 'Create a style…' }).click();
    const name = modal(page).getByRole('textbox', { name: 'Name' });
    await expect(name).not.toHaveValue('');
    await name.fill('My quote');
    await page.evaluate(() => (window as any).__engineClient.armTrap(1, { inside: true }));
    await name.press('Enter');
    await expect(modal(page).getByRole('alert')).toHaveText(
        'Nothing was changed because the editor restarted. Try again.',
        { timeout: ENGINE_START },
    );
    await expect(name).toHaveValue('My quote');
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: ENGINE_START,
    });
    await name.press('Enter');
    await expectBackInText(page);
    await expect(page.locator('.nge-styles__trigger')).toContainText('My quote');
});

test('a cross-reference goes to what the document has now, however fast Enter comes', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openText(page, 'Old name\nbody');
    await dispatch(page, { type: 'APPLY_STYLE', style_id: 'Heading1' });
    const openDialog = async () => ribbonTool(page, 'References', 'Cross-reference');
    await (await openDialog()).click();
    await expect(modal(page).getByRole('option', { name: 'Old name' })).toBeAttached();
    await page.keyboard.press('Escape');
    await expectBackInText(page);

    /* A new first heading; the dialog opens and is confirmed in one breath. */
    await page.keyboard.type('New ');
    await page.keyboard.press('Control+End');
    await settle(page);
    await (await openDialog()).evaluate((button: HTMLElement) => {
        button.click();
        document.querySelector<HTMLFormElement>('.nge-refs')!.requestSubmit();
    });
    await expectBackInText(page);
    expect(await documentText(page)).toBe('New Old name\nbodyNew Old name');
});

test('what the engine refuses is said once, in the dialog that asked', async ({ page }) => {
    test.setTimeout(60_000);
    await openText(page, 'a line');
    /* Every word a surface outside the dialog says from here on. */
    await page.evaluate(() => {
        const w = window as any;
        w.__said = [];
        for (const region of document.querySelectorAll('.nge-toast, .visually-hidden[aria-live]')) {
            new MutationObserver(() => {
                const text = region.textContent!.trim();
                if (text !== '') w.__said.push(text);
            }).observe(region, { childList: true, subtree: true, characterData: true });
        }
    });
    const said = () => page.evaluate(() => (window as any).__said as string[]);
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await modal(page).getByLabel('Left').fill('5');
    await modal(page).getByLabel('Right').fill('5');
    await modal(page).getByRole('button', { name: 'Apply' }).click();
    await expect(modal(page).getByRole('alert')).toHaveText(/leave no room for text/);
    await settle(page);
    expect((await said()).filter((text) => /room/.test(text))).toEqual([]);
    await expect(page.locator('.nge-toast__message')).toHaveCount(0);
    await expect(page.locator('.nge-fm__error')).toHaveCount(0);

    /* The same command from a place without words of its own: the toast. */
    await page.keyboard.press('Escape');
    const refused = await dispatch(page, {
        type: 'SET_PAGE_MARGINS',
        top_pt: 72,
        bottom_pt: 72,
        left_pt: 400,
        right_pt: 400,
    });
    expect(refused.type).toBe('ERROR');
    await expect(page.locator('.nge-toast__message')).toContainText('nothing was changed');
    expect((await said()).filter((text) => /nothing was changed/.test(text))).toHaveLength(1);
});

test('a press on a mark of the ruler moves nothing and is no step to undo', async ({ page }) => {
    await openText(page, 'a line');
    await openTab(page, 'View');
    const before = await documentState(page);
    const sent = () => page.evaluate(() => (window as any).__indents as unknown[]);
    await page.evaluate(() => {
        const w = window as any;
        w.__indents = [];
        w.__engineClient.onCommandReply((cmd: { type: string }) => {
            if (cmd.type === 'SET_PARAGRAPH_INDENT') w.__indents.push(cmd);
        });
    });
    const handles = page.locator('.nge-ruler__handle');
    const count = await handles.count();
    expect(count).toBeGreaterThan(2);
    for (let i = 0; i < count; i++) {
        const box = (await handles.nth(i).boundingBox())!;
        await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
        await page.mouse.down();
        /* A hand is never quite still. */
        await page.mouse.move(box.x + box.width / 2 + 1, box.y + box.height / 2);
        await page.mouse.up();
    }
    expect(await documentState(page)).toEqual(before);
    expect(await sent()).toEqual([]);

    /* And one that is drawn along does. */
    const last = (await handles.last().boundingBox())!;
    await page.mouse.move(last.x + last.width / 2, last.y + last.height / 2);
    await page.mouse.down();
    await page.mouse.move(last.x - 60, last.y + last.height / 2, { steps: 4 });
    await page.mouse.up();
    await expect.poll(async () => (await documentState(page)).undoSteps).toBe(before.undoSteps + 1);
});

test('the letters of an input method keep their Escape: the dialog stays', async ({ page }) => {
    await openText(page, 'a line');
    await burst(page, [{ key: 'k', code: 'KeyK', ctrl: true }]);
    await expect(modal(page)).toBeVisible();
    const box = modal(page).getByRole('textbox').first();
    const escape = (isComposing: boolean) =>
        box.evaluate(
            (el, isComposing) =>
                el.dispatchEvent(
                    new KeyboardEvent('keydown', {
                        key: 'Escape',
                        isComposing,
                        bubbles: true,
                        cancelable: true,
                    }),
                ),
            isComposing,
        );
    await escape(true);
    await settle(page);
    await expect(modal(page)).toBeVisible();
    await escape(false);
    await expectBackInText(page);
});

test('the digits of an Arabic keyboard count in the boxes of the ribbon and of a dialog', async ({
    page,
}) => {
    await openText(page, 'a line');
    await openTab(page, 'Layout');
    const before = page.getByRole('spinbutton', { name: 'Spacing before (pt)' });
    await before.focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.type('١٢٫٥');
    await expect(before).toHaveValue('12.5');
    await page.keyboard.press('Enter');
    await expect(input(page)).toBeFocused();
    await settle(page);
    await expect(before).toHaveValue('12.5');

    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    const size = modal(page).locator('[data-nge-font-slot="Latin"][data-nge-field="size"]');
    await size.focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.type('٢٤');
    await expect(size).toHaveValue('24');
    await page.keyboard.press('Escape');
    await expectBackInText(page);
});

test('a length is typed with its unit, and a comma is a decimal point', async ({ page }) => {
    await openText(page, 'a line');
    const type = async (box: Locator, text: string) => {
        await box.focus();
        await page.keyboard.press('Control+a');
        await page.keyboard.type(text);
    };
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    const margin = (side: string) => modal(page).getByLabel(side, { exact: true });
    await type(margin('Left'), '2 cm');
    /* The comma goes where the caret is. */
    await type(margin('Right'), '15');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.type(',');
    /* Once it is read it stands in the unit of the box, whose arrows step it. */
    await expect(margin('Left')).toHaveValue('0.79');
    await type(margin('Top'), '2 parsecs');
    await page.keyboard.press('Enter');
    await expect(modal(page).getByRole('alert')).toContainText('Enter a');
    await expect(margin('Top')).toHaveValue('1');
    await type(margin('Top'), '٢ سم');
    /* A letter too much, taken back: the number counts all the same. */
    await type(margin('Bottom'), '2x');
    await page.keyboard.press('Backspace');
    await page.keyboard.press('Enter');
    await expectBackInText(page);

    /* The same in the ribbon, and in a box that counts points alone. */
    await openTab(page, 'Layout');
    const before = page.getByLabel('Spacing before (pt)', { exact: true });
    await type(before, '1 cm');
    await page.keyboard.press('Enter');
    await expect(input(page)).toBeFocused();
    await settle(page);
    await expect(before).toHaveValue('28.35');
    await page.keyboard.press('Control+a');
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    await type(
        modal(page).locator('[data-nge-font-slot="Latin"][data-nge-field="size"]'),
        '10,5',
    );
    await page.keyboard.press('Enter');
    await expectBackInText(page);

    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    const margins = /<w:pgMar [^>]*>/.exec(xml)?.[0];
    expect(margins).toContain('w:left="1134"');
    expect(margins).toContain('w:right="2160"');
    expect(margins).toContain('w:top="1134"');
    expect(margins).toContain('w:bottom="2880"');
    expect(xml).toContain('w:before="567"');
    expect(xml).toContain('<w:sz w:val="21"/>');
});

test('OK pressed twice at once converts once and makes one table', async ({ page }) => {
    await openText(page, 'a line');
    const before = await documentState(page);
    const twice = () =>
        modal(page)
            .locator('form')
            .evaluate((form: HTMLFormElement) => {
                form.requestSubmit();
                form.requestSubmit();
            });
    /* The text becomes a table of one cell. */
    await page.keyboard.press('Control+a');
    await (await ribbonTool(page, 'Insert', 'Insert table')).click();
    await page.getByRole('menuitem', { name: 'Convert Text to Table...' }).click();
    await expect(modal(page).getByLabel('Number of columns')).toHaveValue('1');
    await twice();
    await expectBackInText(page);
    expect((await documentState(page)).undoSteps).toBe(before.undoSteps + 1);

    await page.keyboard.press('Control+End');
    await (await ribbonTool(page, 'Insert', 'Insert table')).click();
    await page.getByRole('menuitem', { name: 'Insert Table...' }).click();
    await expect(modal(page).getByLabel('Columns')).toHaveValue('5');
    await twice();
    await expectBackInText(page);
    expect((await documentState(page)).undoSteps).toBe(before.undoSteps + 2);
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await documentText(page)).toBe('a line');
});

test('a link whose text is emptied shows its address', async ({ page }) => {
    await openText(page, 'see here');
    await page.keyboard.press('Control+Shift+ArrowRight');
    await page.keyboard.press('Control+k');
    await modal(page).getByRole('textbox', { name: 'Address' }).fill('example.org');
    await page.keyboard.press('Enter');
    await expectBackInText(page);
    await settle(page);
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Control+k');
    const text = modal(page).getByRole('textbox', { name: 'Display text:' });
    await expect(text).not.toHaveValue('');
    await text.fill('');
    await text.press('Enter');
    await expectBackInText(page);
    expect(await documentText(page)).toContain('example.org');
});

test('a dialog that begins with choices opens on the chosen one, and Tab comes back to it', async ({
    page,
}) => {
    await openText(page, 'A line to look at');
    const choice = (name: string) => modal(page).getByRole('radio', { name });
    await (await ribbonTool(page, 'Insert', 'Drop Cap')).click();
    await page.getByRole('menuitemradio', { name: 'In margin' }).click();
    await settle(page);
    await (await ribbonTool(page, 'Insert', 'Drop Cap')).click();
    await page.getByRole('menuitem', { name: 'Drop Cap Options...' }).click();
    await expect(choice('In margin')).toBeChecked();
    await expect(choice('In margin')).toBeFocused();
    /* Round the dialog: back over the head to OK, and forward again. */
    const ends = [modal(page).getByRole('button', { name: 'Close' }), okOf(page)];
    for (const end of ends) {
        await page.keyboard.press('Shift+Tab');
        await expect(end).toBeFocused();
    }
    for (const stop of [ends[0]!, choice('In margin'), modal(page).getByLabel('Font')]) {
        await page.keyboard.press('Tab');
        await expect(stop).toBeFocused();
    }
    /* Space there chooses nothing else. */
    await page.keyboard.press('Shift+Tab');
    await page.keyboard.press('Space');
    await expect(choice('In margin')).toBeChecked();
    await page.keyboard.press('Escape');
    await expectBackInText(page);

    /* In an endnote the options are those of endnotes. */
    await (await ribbonTool(page, 'References', 'Insert endnote')).click();
    await expect(page.getByRole('button', { name: 'Close endnote editing' })).toBeVisible();
    await (await ribbonTool(page, 'References', 'Note Options')).click();
    await expect(choice('Endnotes')).toBeChecked();
    await expect(choice('Endnotes')).toBeFocused();
});

/* Issue #1444 - whoever opened the dialog: on its button the letters were lost,
 * and the space opened it again. */
for (const [tab, name] of [
    ['Review', 'Restrict Editing'],
    ['Home', 'Paragraph options…'],
    ['Layout', 'Page setup'],
] as const) {
    test(`"${name}" opened with the keys and closed: what is typed next is in the text`, async ({
        page,
    }) => {
        await openText(page, 'text');
        await (await ribbonTool(page, tab, name)).focus();
        await page.keyboard.press('Enter');
        await expect(modal(page)).toBeVisible();
        await page.keyboard.press('Escape');
        await expectBackInText(page);
        await page.keyboard.type('a b ');
        await settle(page);
        await expect(modal(page)).toHaveCount(0);
        expect(await documentText(page)).toBe('a b text');
    });
}

test('a dialog that opens while one writes in a box of the ribbon gives that box the keys back', async ({
    page,
}) => {
    await openText(page, 'text');
    const size = await ribbonTool(page, 'Home', 'Font size (pt)', 'spinbutton');
    await size.focus();
    await page.keyboard.press('F1');
    await expect(modal(page)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(modal(page)).toHaveCount(0);
    await expect(size).toBeFocused();
});
