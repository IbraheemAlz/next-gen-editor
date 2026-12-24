import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { partXml, saveThroughFileMenu } from './helpers/review';
import { openDocx, p } from './helpers/tables';

/* Issues #998 / #974 - the page setup controls of the Layout tab in a document
 * with several sections, by mouse and keyboard; `__engineClient` only records
 * what was sent. What a turned page does with its margins is measured in Word
 * for the web (24 December 2026: 1000 / 1100 / 1200 / 1300 twips came out as
 * 1300 / 1000 / 1100 / 1200, and back). That Word applies a choice to every
 * selected section is its documented behaviour. */

const INPUT = 'textarea[data-nge-hidden-input]';
const PX_PER_TWIP = 96 / 1440;

type Twips = [top: number, right: number, bottom: number, left: number];
const NORMAL: Twips = [1440, 1440, 1440, 1440];
const UNEVEN: Twips = [1000, 1100, 1200, 1300];
const LETTER = '<w:pgSz w:w="12240" w:h="15840"/>';
const LETTER_WIDE = '<w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/>';

const pgMar = ([top, right, bottom, left]: Twips): string =>
    `<w:pgMar w:top="${top}" w:right="${right}" w:bottom="${bottom}" w:left="${left}" ` +
    'w:header="600" w:footer="500" w:gutter="0"/>';

/** One page a section, one line a page: `[<w:pgSz>, margins]` of each. */
function sections(...pages: [size: string, margins: Twips][]): string {
    const sect = ([size, margins]: [string, Twips]) =>
        `<w:sectPr>${size}${pgMar(margins)}<w:cols w:space="720"/></w:sectPr>`;
    const last = pages.at(-1)!;
    return documentXml(
        pages.map((page, i) => p(`Section ${i + 1}`, i + 1 < pages.length ? sect(page) : '')).join('') +
            sect(last),
    );
}

async function open(page: Page, xml: string, n: number): Promise<void> {
    await boot(page);
    await openDocx(page, 'sections.docx', storedDocx(xml));
    await expect(page.locator('.a11y-mirror')).toContainText(`Section ${n}`);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
    await page.evaluate(() => {
        const w = window as any;
        w.__sent = [];
        w.__engineClient.onCommandReply((cmd: { type: string }) => {
            if (/^SET_(PAGE|SECTION|COLUMNS)/.test(cmd.type)) w.__sent.push(cmd);
        });
    });
}

const sent = (page: Page): Promise<any[]> => page.evaluate(() => (window as any).__sent);

const saved = async (page: Page): Promise<string> =>
    partXml(await saveThroughFileMenu(page), 'word/document.xml');

async function press(page: Page, ...keys: string[]): Promise<void> {
    await page.locator(INPUT).focus();
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
}

const button = (page: Page, name: string): Locator =>
    page.getByRole('button', { name, exact: true });

/** Open the menu `name`, read what is checked and what its button says. */
async function openMenu(page: Page, name: string): Promise<{ checked: string[]; title: string }> {
    await openTab(page, 'Layout');
    const title = (await button(page, name).getAttribute('title')) ?? '';
    await button(page, name).click();
    const checked = await page
        .getByRole('menu')
        .locator('[aria-checked="true"]')
        .evaluateAll((els) =>
            els.map((el) =>
                (el.querySelector('.nge-layout-menu__name') ?? el).textContent!.trim(),
            ),
        );
    return { checked, title };
}

async function checkedIn(page: Page, name: string): Promise<string[]> {
    const { checked } = await openMenu(page, name);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('menu')).toHaveCount(0);
    return checked;
}

async function choose(page: Page, menu: string, item: RegExp): Promise<void> {
    await openMenu(page, menu);
    await page.getByRole('menuitemradio', { name: item }).click();
    await settle(page);
}

/** The caret's page card and its place on it. */
async function caret(page: Page): Promise<{ page: number; x: number; card: [number, number] }> {
    await settle(page);
    return page.evaluate(() => {
        const el = document.querySelector<HTMLElement>('.editor-page .caret')!;
        const card = el.closest<HTMLElement>('.editor-page')!;
        const box = card.getBoundingClientRect();
        return {
            page: Number(card.dataset.pageIndex),
            x: parseFloat(el.style.left),
            card: [Math.round(box.width), Math.round(box.height)] as [number, number],
        };
    });
}

const dialog = (page: Page): Locator => page.getByRole('dialog', { name: 'Page Setup' });

async function openDialog(page: Page): Promise<Locator> {
    await openTab(page, 'Layout');
    await button(page, 'Page setup').click();
    await expect(dialog(page)).toBeVisible();
    return dialog(page);
}

/** What the fields say: width, height, then top, right, bottom, left. */
const fields = (d: Locator): Promise<string[]> =>
    Promise.all(
        ['Width', 'Height', 'Top', 'Right', 'Bottom', 'Left'].map((name) =>
            d.getByLabel(name, { exact: true }).inputValue(),
        ),
    );

async function apply(page: Page): Promise<void> {
    await dialog(page).getByRole('button', { name: 'Apply' }).click();
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);
}

test('Ctrl+A, then Narrow: every section gets it, and one Undo takes it back (#998)', async ({
    page,
}) => {
    const wide: Twips = [1440, 2880, 1440, 2880];
    const source = sections([LETTER, NORMAL], [LETTER_WIDE, wide], [LETTER, UNEVEN]);
    await open(page, source, 3);
    await press(page, 'Control+a');

    const { checked, title } = await openMenu(page, 'Margins');
    expect(checked, 'the sections differ').toEqual([]);
    expect(title).toBe('Set the margins of the 3 selected sections');
    await page.getByRole('menuitemradio', { name: /^Narrow/ }).click();
    await settle(page);
    expect(await checkedIn(page, 'Margins')).toEqual(['Narrow']);
    const narrow: Twips = [720, 720, 720, 720];
    expect(await saved(page)).toBe(
        sections([LETTER, narrow], [LETTER_WIDE, narrow], [LETTER, narrow]),
    );
    /* The engine says which sections: the shell sends no position. */
    expect((await sent(page)).map((cmd) => [cmd.type, 'at' in cmd])).toEqual([
        ['SET_PAGE_MARGINS', false],
    ]);
    for (const n of [0, 1, 2]) {
        await press(page, 'Control+Home', ...Array<string>(n).fill('ArrowDown'));
        const at = await caret(page);
        expect([at.page, Math.round(at.x)], `section ${n + 1} on its page`).toEqual([n, 48]);
    }

    await press(page, 'Control+z');
    expect(await saved(page)).toBe(source);
    await openTab(page, 'Home');
    await expect(button(page, 'Undo')).toBeDisabled();
});

test('a caret changes its own section only (#998)', async ({ page }) => {
    await open(page, sections([LETTER, NORMAL], [LETTER, NORMAL], [LETTER, NORMAL]), 3);
    await press(page, 'ArrowDown');
    expect((await openMenu(page, 'Margins')).title).toBe('Set the margins of the section');
    await page.getByRole('menuitemradio', { name: /^Wide/ }).click();
    await settle(page);
    expect(await saved(page)).toBe(
        sections([LETTER, NORMAL], [LETTER, [1440, 2880, 1440, 2880]], [LETTER, NORMAL]),
    );
});

test('Orientation turns the margins with the page, and back (#974)', async ({ page }) => {
    const source = sections([LETTER, UNEVEN], [LETTER, NORMAL]);
    await open(page, source, 2);
    expect(await checkedIn(page, 'Orientation')).toEqual(['Portrait']);

    await choose(page, 'Orientation', /^Landscape$/);
    expect(await caret(page)).toEqual({ page: 0, x: 1200 * PX_PER_TWIP, card: [1056, 816] });
    expect(await checkedIn(page, 'Orientation')).toEqual(['Landscape']);
    expect(await saved(page)).toBe(
        sections([LETTER_WIDE, [1300, 1000, 1100, 1200]], [LETTER, NORMAL]),
    );

    /* The way it lies already: nothing to undo. */
    await choose(page, 'Orientation', /^Landscape$/);
    await choose(page, 'Orientation', /^Portrait$/);
    expect(await saved(page)).toBe(source);
    await press(page, 'Control+z');
    expect(await checkedIn(page, 'Orientation')).toEqual(['Landscape']);
    await press(page, 'Control+z');
    expect(await saved(page)).toBe(source);
    await openTab(page, 'Home');
    await expect(button(page, 'Undo')).toBeDisabled();
});

test('Size gives the selected sections new paper; each lies as it did (#998)', async ({ page }) => {
    await open(page, sections([LETTER, UNEVEN], [LETTER_WIDE, NORMAL], [LETTER, NORMAL]), 3);
    /* From the first section into the second. */
    await press(page, 'Shift+ArrowDown', 'Shift+End');
    const { checked, title } = await openMenu(page, 'Size');
    expect(checked, 'both are Letter').toEqual(['Letter']);
    expect(title).toBe('Choose the paper size of the 2 selected sections');
    await page.getByRole('menuitemradio', { name: /^A4/ }).click();
    await settle(page);
    expect(await saved(page)).toBe(
        sections(
            ['<w:pgSz w:w="11906" w:h="16838"/>', UNEVEN],
            ['<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>', NORMAL],
            [LETTER, NORMAL],
        ),
    );
    await press(page, 'Control+a');
    expect(await checkedIn(page, 'Size'), 'A4 and Letter').toEqual([]);
    expect(await checkedIn(page, 'Orientation'), 'both ways').toEqual([]);

    /* The last entry leads to a size of one's own. */
    await openMenu(page, 'Size');
    await page.getByRole('menuitem', { name: 'More Paper Sizes' }).click();
    await expect(dialog(page).getByLabel('Paper size')).toBeFocused();
});

test('Page Setup shows the turned margins before Apply, and an entry after it counts (#974)', async ({
    page,
}) => {
    /* 1 in = 72 pt in the dialog, the file has twentieths of a point. */
    const own: Twips = [720, 1440, 2160, 2880];
    await open(page, sections([LETTER, own], [LETTER, NORMAL]), 2);
    const d = await openDialog(page);
    expect(await fields(d)).toEqual(['8.5', '11', '0.5', '1', '1.5', '2']);
    await d.getByRole('radio', { name: 'Landscape' }).click();
    expect(await fields(d)).toEqual(['11', '8.5', '2', '0.5', '1', '1.5']);
    await d.getByRole('radio', { name: 'Portrait' }).click();
    expect(await fields(d)).toEqual(['8.5', '11', '0.5', '1', '1.5', '2']);

    /* A page wider than it is high lies in landscape. */
    await d.getByLabel('Width', { exact: true }).fill('14');
    await page.keyboard.press('Tab');
    await expect(d.getByRole('radio', { name: 'Landscape' })).toHaveAttribute('aria-checked', 'true');
    await expect(d.getByLabel('Paper size')).toHaveValue('custom');
    expect(await fields(d)).toEqual(['14', '11', '2', '0.5', '1', '1.5']);
    await d.getByLabel('Paper size').selectOption({ label: 'Legal' });
    expect(await fields(d)).toEqual(['14', '8.5', '2', '0.5', '1', '1.5']);
    await d.getByLabel('Top', { exact: true }).fill('1.25');
    await apply(page);

    expect(await saved(page)).toBe(
        sections(
            ['<w:pgSz w:w="20160" w:h="12240" w:orient="landscape"/>', [1800, 720, 1440, 2160]],
            [LETTER, NORMAL],
        ),
    );
    expect(await sent(page), 'one command with what was changed').toEqual([
        {
            type: 'SET_PAGE_SETUP',
            paper: { width_pt: 612, height_pt: 1008 },
            orientation: 'Landscape',
            margins: { top_pt: 90 },
        },
    ]);
    await press(page, 'Control+z');
    expect(await saved(page)).toBe(sections([LETTER, own], [LETTER, NORMAL]));
});

test('Page Setup for sections that differ: empty fields stay out of it, "Whole document" is all (#998)', async ({
    page,
}) => {
    const source = sections([LETTER, UNEVEN], [LETTER, NORMAL], [LETTER_WIDE, NORMAL]);
    await open(page, source, 3);
    await press(page, 'Shift+ArrowDown', 'Shift+End');
    const d = await openDialog(page);
    await expect(d).toContainText('of the 2 selected sections');
    expect(await fields(d)).toEqual(['8.5', '11', '', '', '', '']);
    await expect(d.getByLabel('Top', { exact: true })).toHaveAttribute('placeholder', 'Mixed');
    const applyTo = d.getByLabel('Apply to');
    expect(await applyTo.locator('option').allTextContents()).toEqual([
        'Selected sections',
        'Whole document',
    ]);

    /* Not a number, and out of range: said, and nothing entered. */
    const top = d.getByLabel('Top', { exact: true });
    await top.pressSequentially('30');
    await page.keyboard.press('Enter');
    await expect(d.getByRole('alert')).toContainText('Enter a margin from 0" to 22"');
    await expect(top).toHaveValue('');

    /* One margin for both; the other three stay each section's own. */
    await top.fill('0.5');
    await apply(page);
    expect(await saved(page)).toBe(
        sections([LETTER, [720, 1100, 1200, 1300]], [LETTER, [720, 1440, 1440, 1440]], [LETTER_WIDE, NORMAL]),
    );

    /* The whole document gets what is changed; the third page keeps the way
       it lies. */
    await openDialog(page);
    await expect(top).toHaveValue('0.5');
    await d.getByLabel('Left', { exact: true }).fill('1');
    await page.keyboard.press('Tab');
    await applyTo.selectOption({ label: 'Whole document' });
    await expect(d.getByRole('status')).toHaveText(
        'All 3 sections get what you changed here and keep the rest.',
    );
    await apply(page);
    const left = (m: Twips): Twips => [m[0], m[1], m[2], 1440];
    expect(await saved(page)).toBe(
        sections(
            [LETTER, left([720, 1100, 1200, 1300])],
            [LETTER, [720, 1440, 1440, 1440]],
            [LETTER_WIDE, NORMAL],
        ),
    );

    /* With nothing changed it is the page setup the dialog shows. */
    await press(page, 'Control+Home');
    await openDialog(page);
    expect(await applyTo.locator('option').allTextContents()).toEqual([
        'This section',
        'Whole document',
    ]);
    await applyTo.selectOption({ label: 'Whole document' });
    await expect(d.getByRole('status')).toHaveText('All 3 sections get the page setup shown here.');
    await apply(page);
    const same: [string, Twips] = [LETTER, [720, 1100, 1200, 1440]];
    expect(await saved(page)).toBe(sections(same, same, same));

    /* Three visits, three steps. */
    await press(page, 'Control+z', 'Control+z', 'Control+z');
    expect(await saved(page)).toBe(source);
});
