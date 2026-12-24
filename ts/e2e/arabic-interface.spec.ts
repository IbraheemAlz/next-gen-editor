import { test, expect, type Locator, type Page } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import { boot, settle } from './helpers/editor';
import { openFile, type PickedFile } from './helpers/files';
import { clickRect, insertPng, pixels, waitForImages } from './helpers/images';
import { ar, told, Walk } from './helpers/interface-walk';
import { replyTo } from './helpers/replies';
import { DOCX_MIME } from './helpers/tables';

/* Issue #454 - the interface in Arabic (`packages/ui/src/language.ts`): chosen
 * in Settings or by the browser, everything around the page speaks it and
 * stands the other way round, the page itself stays as it is. That every word
 * HAS its Arabic is the business of `src/interface-words.test.ts`; here each
 * tab, menu and dialog is opened, and what still reads English, is cut off or
 * lies outside the window is named. */

const fixture = (name: string): string =>
    fileURLToPath(new URL(`./fixtures/${name}`, import.meta.url));

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const tabs = (page: Page) => page.locator('.nge-ribbon').getByRole('tab');
const tab = (page: Page, name: string) => tabs(page).and(page.getByRole('tab', { name, exact: true }));
const button = (page: Page, name: string) =>
    page.getByRole('button', { name, exact: true }).filter({ visible: true }).first();

/** Settings > Language of the interface. */
async function speak(page: Page, settings: string, language: 'العربية' | 'English'): Promise<void> {
    await button(page, settings).click();
    await page.getByRole('menuitemradio', { name: language, exact: true }).click();
    await expect(page.getByRole('menu')).toHaveCount(0);
}

async function startIn(page: Page, language: 'ar' | 'en'): Promise<void> {
    await page.addInitScript((is) => localStorage.setItem('nge.language', is), language);
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    await settle(page);
}

/** What is measured on the page, from the page's own corner, and its ink. */
async function onThePage(page: Page): Promise<{ words: string[]; places: number[]; ink: unknown }> {
    await settle(page);
    const laid = await page.evaluate(() => {
        const sheet = document.querySelector('.editor-page')!.getBoundingClientRect();
        const on = [
            ...document.querySelectorAll(
                '.editor-page .caret, .nge-ruler__tick-label, .nge-ruler__handle, .nge-ruler__margin',
            ),
        ];
        return {
            words: on.map((el) => el.textContent ?? ''),
            places: [
                sheet.width,
                sheet.height,
                ...on.flatMap((el) => {
                    const r = el.getBoundingClientRect();
                    return [r.left - sheet.left, r.width];
                }),
            ],
        };
    });
    const grid = Array.from({ length: 2000 }, (_, i) => ({
        x: 90 + (i % 200) * 3,
        y: 96 + Math.floor(i / 200) * 4,
    }));
    return { ...laid, ink: await pixels(page, grid) };
}

test('Settings turns everything around the page to Arabic and back; the page stays', async ({
    page,
}) => {
    await page.setViewportSize({ width: 1475, height: 900 });
    await startIn(page, 'en');
    await page.keyboard.type('One line of English');
    await page.keyboard.press('Enter');
    await page.keyboard.insertText('وسطر من العربية');
    await page.keyboard.press('ControlOrMeta+f');
    const pane = page.locator('.nge-navigation');
    await expect(pane).toBeVisible();

    const html = page.locator('html');
    const x = async (what: Locator) => (await what.boundingBox())!.x;
    const sheet = page.locator('.editor-page').first();
    const before = await onThePage(page);
    expect(before.words.filter((w) => /\d/.test(w)).length).toBeGreaterThan(5);
    expect(new Set((before.ink as unknown[]).map(String)).size).toBeGreaterThan(2);
    expect(await x(tabs(page).nth(0))).toBeLessThan(await x(tabs(page).nth(1)));
    expect(await x(pane)).toBeLessThan(await x(sheet));

    await speak(page, 'Settings', 'العربية');
    await expect(html).toHaveAttribute('dir', 'rtl');
    await expect(html).toHaveAttribute('lang', 'ar');
    await expect(tab(page, 'الصفحة الرئيسية')).toBeVisible();
    await expect(tab(page, 'إدراج')).toBeVisible();
    await expect(tab(page, 'Home')).toHaveCount(0);
    expect(await x(tabs(page).nth(0))).toBeGreaterThan(await x(tabs(page).nth(1)));
    expect(await x(pane)).toBeGreaterThan(await x(sheet));
    const arabic = await onThePage(page);
    expect(arabic.words).toEqual(before.words);
    arabic.places.forEach((n, i) => expect(n).toBeCloseTo(before.places[i]!, 0));
    expect(arabic.ink).toEqual(before.ink);

    await speak(page, ar('Settings'), 'English');
    await expect(html).toHaveAttribute('lang', 'en');
    await expect(html).toHaveAttribute('dir', '');
    await expect(tab(page, 'Home')).toBeVisible();
    expect(await x(tabs(page).nth(0))).toBeLessThan(await x(tabs(page).nth(1)));
    expect(await onThePage(page)).toEqual(before);
});

test('left and right stay where they are, whatever the interface speaks', async ({ page }) => {
    await page.setViewportSize({ width: 1475, height: 900 });
    await startIn(page, 'ar');
    await tab(page, ar('Layout')).click();
    const turned = async (name: string): Promise<boolean> => {
        const icon = page.locator(`[data-icon="${name}"]`).filter({ visible: true }).first();
        return icon.evaluate((svg) => getComputedStyle(svg).transform !== 'none');
    };
    expect(await turned('undo')).toBe(true);
    expect(await turned('indent-left')).toBe(false);
    expect(await turned('indent-right')).toBe(false);

    await tab(page, ar('Insert')).click();
    await button(page, ar('Insert table')).click();
    await page.getByRole('menuitem', { name: 'جدول 2 × 2', exact: true }).click();
    await tab(page, ar('Table')).click();
    /* From the square for "start" to the one for "end". */
    const goes = async (): Promise<'right' | 'left'> => {
        await button(page, ar('Table Layout')).click();
        const square = (name: string) => page.getByRole('menuitemradio', { name: ar(name) });
        const from = (await square('Align Top Start').boundingBox())!;
        const to = (await square('Align Top End').boundingBox())!;
        await page.keyboard.press('Escape');
        return from.x < to.x ? 'right' : 'left';
    };
    expect(await goes()).toBe('right');
    await input(page).focus();
    await page.keyboard.insertText('كلمة');
    await settle(page);
    expect(await goes()).toBe('left');
});

test.describe('a browser that asks for Arabic', () => {
    test.use({ locale: 'ar-SA' });

    test('gets it until somebody chooses, and the choice is kept', async ({ page }) => {
        await boot(page);
        await expect(page.locator('html')).toHaveAttribute('dir', 'rtl');
        await expect(tab(page, 'الصفحة الرئيسية')).toBeVisible();
        await speak(page, ar('Settings'), 'English');
        await boot(page);
        await expect(tab(page, 'Home')).toBeVisible();
        await expect(page.locator('html')).not.toHaveAttribute('dir', 'rtl');
    });
});

test('a screen reader hears Arabic: the names in the document, what a command did', async ({
    page,
}) => {
    await startIn(page, 'en');
    await insertPng(page, '#2060c0');
    const mirror = page.locator('.a11y-mirror');
    await expect(mirror.getByRole('img', { name: 'Image' })).toBeAttached();
    await speak(page, 'Settings', 'العربية');
    await expect(mirror).toHaveAttribute('aria-label', ar('Document'));
    await expect(mirror.getByRole('img', { name: ar('Image') })).toBeAttached();

    await tab(page, ar('Insert')).click();
    await button(page, ar('Insert table')).click();
    await page
        .getByRole('menuitem', { name: ar('{cols} × {rows} table', { cols: 3, rows: 2 }), exact: true })
        .click();
    await told(page);
    await expect(page.locator('[aria-live="polite"].visually-hidden')).toHaveText(
        'تم إدراج جدول، عدد الصفوف 2 وعدد الأعمدة 3',
    );
});

for (const width of [1280, 1475]) {
    test(`nothing is English, cut off or outside in the tabs, menus and dialogs (${width} px)`, async ({
        page,
    }) => {
        test.setTimeout(600_000);
        await page.setViewportSize({ width, height: 900 });
        await startIn(page, 'ar');
        const walk = new Walk(page);
        const ribbon = page.locator('.nge-ribbon');
        await page.keyboard.insertText('كلمة أولى');
        await settle(page);
        await walk.look('start');
        for (const each of await tabs(page).filter({ visible: true }).all()) {
            const name = await each.innerText();
            await each.click();
            await walk.look(name);
            await walk.doors(ribbon, name);
        }
        await walk.doors(page.locator('.nge-shell__statusbar'), 'status bar');

        /* The tabs that come with what is selected. */
        await tab(page, ar('Insert')).click();
        await button(page, ar('Insert table')).click();
        await page.getByRole('menuitem', { name: 'جدول 2 × 2', exact: true }).click();
        await tab(page, ar('Table')).click();
        await walk.look('table');
        await walk.doors(ribbon, 'table');
        const inCell = (await page.locator('.caret').boundingBox())!;
        await walk.door(async () => {
            await page.mouse.click(inCell.x + 4, inCell.y + 4, { button: 'right' });
            /* It asks the engine what is there, and opens with the answer. */
            await expect(page.getByRole('menu')).toBeVisible();
        }, 'right click in a table');
        await page.keyboard.press('ControlOrMeta+End');
        await insertPng(page, '#2060c0', { width: 60, height: 40 });
        await clickRect(page, (await waitForImages(page, 1))[0]!.rect);
        await tab(page, ar('Picture')).click();
        await walk.look('picture');
        await walk.doors(ribbon, 'picture');
        await walk.doors(page.locator('.editor-page').first(), 'picture');
        await page.keyboard.press('Escape');
        await tab(page, ar('Insert')).click();
        await button(page, ar('Insert text box')).click();
        await told(page);
        await page.keyboard.press('Escape');
        await tab(page, ar('Shape')).click();
        await walk.look('shape');
        await walk.doors(ribbon, 'shape');
        await page.keyboard.press('Escape');
        await tab(page, ar('Insert')).click();
        await button(page, ar('Equation')).click();
        await told(page);
        await tab(page, ar('Equation')).click();
        await walk.look('equation');
        await walk.doors(ribbon, 'equation');
        await tab(page, ar('Insert')).click();
        await walk.door(
            () => button(page, ar('Edit header')).click(),
            'header',
        );
        await tab(page, ar('Header & Footer')).click();
        await walk.look('header');
        await walk.doors(ribbon, 'header');

        expect(walk.found).toEqual([]);
        /* Fewer is a walk that did not get far, not an interface that shrank. */
        expect(walk.opened).toBeGreaterThan(60);
        expect(walk.dialogs).toBeGreaterThan(25);
    });
}

test('what opens from the page, and what the editor answers, is Arabic too', async ({ page }) => {
    test.setTimeout(240_000);
    await page.setViewportSize({ width: 1280, height: 900 });
    await startIn(page, 'ar');
    const walk = new Walk(page);
    const text = input(page);
    await page.keyboard.insertText('كلمة أولى وكلمة ثانية');

    /* It asks for selected text. */
    await page.keyboard.press('ControlOrMeta+a');
    await told(page);
    await tab(page, ar('Insert')).click();
    await button(page, ar('Insert table')).click();
    await page.getByRole('menuitem', { name: ar('Convert Text to Table...') }).click();
    const convert = page.getByRole('dialog', { name: ar('Convert Text to Table') });
    await convert.getByRole('combobox', { name: ar('Separate text at') }).selectOption('OTHER');
    await walk.look('text to table');
    await convert.getByRole('button', { name: ar('OK') }).click();
    await expect(convert.getByRole('alert')).not.toBeEmpty();
    await walk.look('no character to separate the text with');
    await convert.getByRole('button', { name: ar('Cancel') }).click();
    await expect(convert).toHaveCount(0);

    await page.keyboard.press('ControlOrMeta+h');
    const pane = page.locator('.nge-navigation');
    await pane.getByRole('textbox', { name: ar('Search in document') }).fill('كلمة');
    await told(page);
    await expect(pane.locator('.nge-navigation__row').first()).toBeVisible();
    await walk.look('find');
    await pane.getByRole('button', { name: ar('Search options') }).click();
    await walk.look('search options');
    await page.keyboard.press('Escape');
    await pane.getByRole('button', { name: ar('Replace All') }).click();
    await told(page);
    await expect(pane.locator('.nge-navigation__done')).not.toBeEmpty();
    await walk.look('replaced');
    await button(page, ar('Close navigation')).click();

    await tab(page, ar('Review')).click();
    await text.focus();
    await page.keyboard.press('ControlOrMeta+a');
    await button(page, ar('New comment')).click();
    await walk.look('new comment');
    await page.getByPlaceholder(ar('Author')).fill('سارة');
    await page.getByPlaceholder(ar('Comment text…')).fill('ملاحظة');
    await page.getByRole('button', { name: ar('Comment'), exact: true }).click();
    const card = page.locator('.nge-cm__card');
    await card.getByRole('button', { name: ar('Reply to comment') }).click();
    await walk.look('reply');
    await card.getByRole('button', { name: ar('Resolve comment') }).click();
    await told(page);
    await expect(card.getByRole('button', { name: ar('Reopen comment') })).toBeVisible();
    await walk.look('resolved');

    await button(page, ar('Track changes')).click();
    await text.focus();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.insertText(' جديد');
    await page.keyboard.press('ControlOrMeta+Shift+Home');
    await page.keyboard.press('ControlOrMeta+b');
    await told(page);
    await expect(page.locator('.nge-tc__row')).toHaveCount(2);
    await walk.look('changes');
    await button(page, ar('Restrict Editing')).click();
    await walk.look('restrict editing');
    await page.keyboard.press('Escape');

    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('ControlOrMeta+k');
    await page.getByRole('textbox', { name: ar('Address') }).fill('example.com');
    await page.getByRole('textbox', { name: ar('Display text:') }).fill('رابط');
    await walk.look('link');
    await page.getByRole('dialog').getByRole('button', { name: ar('Insert') }).click();
    await settle(page);
    const end = (await page.locator('.caret').boundingBox())!;
    await page.mouse.move(end.x + 8, end.y + end.height / 2);
    await expect(page.locator('.nge-linktip')).toBeVisible();
    await walk.look('pointer on a link');
    await page.mouse.click(end.x + 8, end.y + end.height / 2);
    await expect(page.locator('.nge-linkcard')).toBeVisible();
    await walk.look('link card');

    await tab(page, ar('References')).click();
    await button(page, ar('Insert footnote')).click();
    await told(page);
    await expect(button(page, ar('Close footnote editing'))).toBeVisible();
    await walk.look('footnote');
    await button(page, ar('Close footnote editing')).click();
    await tab(page, ar('Insert')).click();
    await button(page, ar('Insert text box')).click();
    await told(page);
    await expect(button(page, ar('Close text box editing'))).toBeVisible();
    await walk.look('text box');

    await button(page, ar('File')).click();
    await page.getByRole('menuitem', { name: ar('New') }).click();
    await told(page);
    const question = page.getByRole('dialog', { name: ar('Save your changes?') });
    await expect(question).toBeVisible();
    await walk.look('unsaved changes');
    await question.getByRole('button', { name: ar('Don’t save') }).click();
    await told(page);
    await expect(question).toHaveCount(0);
    const refused = (file: PickedFile) =>
        replyTo(page, ['OPEN_DOCUMENT'], () =>
            page.locator('.nge-fm input[type="file"]').setInputFiles(file),
        );
    await refused({ name: 'تالف.docx', mimeType: DOCX_MIME, buffer: Buffer.from('no package') });
    await expect(page.locator('.nge-fm__error')).toBeVisible();
    await walk.look('a damaged file');
    await refused(fixture('encrypted_agile.docx'));
    const locked = page.getByRole('dialog', { name: ar('Password required') });
    await locked.locator('input').fill('wrong');
    await replyTo(page, ['OPEN_DOCUMENT'], () =>
        locked.getByRole('button', { name: ar('Open') }).click(),
    );
    await expect(locked.getByRole('alert')).not.toBeEmpty();
    await walk.look('password');
    await locked.getByRole('button', { name: ar('Cancel') }).click();
    await openFile(page, fixture('forms_protected.docx'));
    await expect(page.locator('.nge-protection')).toBeVisible();
    await page.locator('.nge-protection').click();
    await walk.look('protected');
    await page.keyboard.press('Escape');
    await text.focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.type('x');
    await settle(page);
    await expect(page.locator('.nge-toast__message')).toBeVisible();
    await walk.look('refused');

    expect(walk.found).toEqual([]);
});
