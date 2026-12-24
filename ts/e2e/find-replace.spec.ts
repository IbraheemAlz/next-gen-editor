import { test, expect, type Locator, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, burst, documentText, settle } from './helpers/editor';
import { decideAll, reviewRows, setTracking } from './helpers/review';

/* Issue #845 — find and replace through the Navigation pane and real keys:
 * what is found, what is highlighted and where, what gets selected, and what
 * a replacement leaves. Matching itself is tested in the engine
 * (`find_tests.rs`, `find_replace_tests.rs`), the pane's bookkeeping in
 * `findSession.test.ts`. */

const BOX = '.nge-navigation input[aria-label="Search in document"]';
const pane = (page: Page): Locator => page.locator('.nge-navigation');
const box = (page: Page): Locator => page.locator(BOX);
const count = (page: Page): Locator => page.locator('.nge-navigation__count > p');
const rows = (page: Page): Locator => page.locator('.nge-navigation__rows .nge-navigation__row');
const highlights = (page: Page): Locator => page.locator('.nge-find-highlight');

async function open(page: Page, text: string, format = 'plain_text'): Promise<void> {
    const reply = await page.evaluate(
        async ([text, format]) => {
            const d = (window as any).__dispatch;
            const evt = await d({
                type: 'OPEN_DOCUMENT',
                bytes: new TextEncoder().encode(text),
                format,
                name: 'find',
            });
            return evt.type as string;
        },
        [text, format] as const,
    );
    expect(reply).toBe('DOCUMENT_LOADED');
    await settle(page);
}

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((cmd) => (window as any).__dispatch(cmd), cmd);

/** What the engine's selection covers (the document is not touched). */
async function selected(page: Page): Promise<string> {
    const clip = await dispatch(page, { type: 'GET_SELECTION_AS_CLIPBOARD' });
    return clip.plain as string;
}

interface Box {
    x: number;
    y: number;
    width: number;
    height: number;
}

/** Where the elements are in the window, or with `inPage` on their page
 *  (the page itself moves: a view scrolls, the header mode adds a toolbar
 *  row). */
const boxes = (of: Locator, inPage = false): Promise<Box[]> =>
    of.evaluateAll(
        (els, inPage) =>
            els.map((el) => {
                const r = el.getBoundingClientRect();
                const p = inPage ? el.closest('.editor-page')!.getBoundingClientRect() : undefined;
                return {
                    x: r.x - (p?.x ?? 0),
                    y: r.y - (p?.y ?? 0),
                    width: r.width,
                    height: r.height,
                };
            }),
        inPage,
    );

/** The document's selection, on its page. */
const selection = async (page: Page): Promise<Box> => {
    const [at] = await boxes(page.locator('.selection-rect'), true);
    if (at === undefined) throw new Error('nothing is selected');
    return at;
};

const near = (a: Box, b: Box): boolean =>
    Math.abs(a.x - b.x) < 1.5 && Math.abs(a.y - b.y) < 1.5 && Math.abs(a.width - b.width) < 1.5;

test('Ctrl+F finds while typing, and Enter walks the matches', async ({ page }) => {
    await boot(page);
    await open(page, 'The zcat sat.\nconzcat and ZCAT\nnothing here\nzcats');
    await page.keyboard.press('Control+f');
    await expect(box(page)).toBeFocused();
    await expect(pane(page).getByText('Search for a word or phrase in your document.')).toBeVisible();

    await page.keyboard.type('zcat');
    await expect(count(page)).toHaveText('Result 1 of 4');
    await expect(box(page), 'typing goes on in the box').toBeFocused();
    expect(await selected(page)).toBe('zcat');
    await expect(rows(page)).toHaveText([
        'The zcat sat.',
        'conzcat and ZCAT',
        'conzcat and ZCAT',
        'zcats',
    ]);
    await expect(rows(page).nth(2).locator('b')).toHaveText('ZCAT');
    await expect(rows(page).nth(0)).toHaveAttribute('aria-current', 'true');

    /* Every match is highlighted but the current one, which is selected:
       each highlight is where its match is selected later. */
    await expect(highlights(page)).toHaveCount(3);
    const drawn = await boxes(highlights(page), true);
    for (const n of [2, 3, 4]) {
        await page.keyboard.press('Enter');
        await expect(count(page)).toHaveText(`Result ${n} of 4`);
        await settle(page);
        const at = await selection(page);
        expect(near(at, drawn[n - 2]!), `match ${n}: ${JSON.stringify([at, drawn])}`).toBe(true);
    }
    await page.keyboard.press('Enter');
    await expect(count(page), 'round to the first').toHaveText('Result 1 of 4');
    await page.keyboard.press('Shift+Enter');
    await expect(count(page), 'and back to the last').toHaveText('Result 4 of 4');
    await page.keyboard.press('Shift+F3');
    await expect(count(page), 'Shift+F3 in the pane').toHaveText('Result 3 of 4');

    /* A click on a row, and F3 from the document. */
    await rows(page).nth(1).click();
    await expect(count(page)).toHaveText('Result 2 of 4');
    await page.keyboard.press('Escape');
    await expect(pane(page)).toHaveCount(0);
    await expect(highlights(page)).toHaveCount(0);
    expect(await selected(page), 'the match stays selected').toBe('zcat');
    await page.keyboard.press('F3');
    await expect(count(page)).toHaveText('Result 3 of 4');
    /* Shift+F3 there is Word's Change Case: F3 goes round. */
    for (const n of [4, 1, 2]) {
        await page.keyboard.press('F3');
        await expect(count(page)).toHaveText(`Result ${n} of 4`);
    }
    expect(await selected(page)).toBe('zcat');

    /* The focus is in the document: typing replaces the match, and the
       list follows. */
    await page.keyboard.type('dog');
    await expect(count(page)).toHaveText('3 results');
    await expect(highlights(page)).toHaveCount(3);
    await page.keyboard.press('Control+z');
    await expect(count(page)).toHaveText(/of 4|4 results/);
    expect(await documentText(page)).toBe('The zcat sat.\nconzcat and ZCAT\nnothing here\nzcats');
});

test('the box starts with the selected words', async ({ page }) => {
    await boot(page);
    await open(page, 'one two\nTwo one two');
    await page.keyboard.press('Control+Shift+ArrowRight');
    await page.keyboard.press('Control+f');
    await expect(box(page)).toHaveValue(/^one ?$/);
    await expect(count(page)).toHaveText('Result 1 of 2');
    /* Typing replaces them. */
    await page.keyboard.type('two');
    await expect(box(page)).toHaveValue('two');
    await expect(count(page)).toHaveText('Result 1 of 3');
    /* Ctrl+H in the box goes on with its text, not with the match "Two". */
    await page.keyboard.press('Enter');
    await expect(count(page)).toHaveText('Result 2 of 3');
    await page.keyboard.press('Control+h');
    await expect(page.getByRole('tab', { name: 'Replace' })).toHaveAttribute(
        'aria-selected',
        'true',
    );
    await expect(box(page)).toBeFocused();
    await expect(box(page)).toHaveValue('two');
});

test('the filter narrows the search and says so', async ({ page }) => {
    await boot(page);
    await open(page, 'zcat ZCAT zcats conzcat');
    await page.keyboard.press('Control+f');
    await page.keyboard.type('zcat');
    await expect(count(page)).toHaveText('Result 1 of 4');
    const option = (name: string): Locator => page.getByRole('menuitemcheckbox', { name });
    await page.getByRole('button', { name: 'Search options' }).click();
    await option('Whole words only').click();
    await expect(count(page)).toHaveText('Result 1 of 2');
    await option('Match case').click();
    await expect(count(page)).toHaveText('Result 1 of 1');
    await expect(option('Match case')).toHaveAttribute('aria-checked', 'true');
    const said = page.locator('.nge-navigation__options');
    await expect(said).toHaveText('(Match case, Whole words only)');
    /* Ctrl+F goes back to the box, its text and options kept. */
    await page.keyboard.press('Control+f');
    await settle(page);
    await expect(option('Match case')).toHaveCount(0);
    await expect(box(page)).toBeFocused();
    await expect(box(page)).toHaveValue('zcat');
    await expect(said).toHaveText('(Match case, Whole words only)');
    await expect(count(page)).toHaveText('Result 1 of 1');
    /* The first Escape closes the menu, the next one the pane. */
    await page.getByRole('button', { name: 'Search options' }).click();
    await page.keyboard.press('Escape');
    await expect(option('Match case')).toHaveCount(0);
    await expect(pane(page)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(pane(page)).toHaveCount(0);
});

test('Replace takes one match, Replace All the rest as one step', async ({ page }) => {
    await boot(page);
    await open(page, 'zcat one\nZCAT two\nZcat three\nzcat four');
    await page.keyboard.press('Control+h');
    await expect(box(page)).toBeFocused();
    const replace = page.getByRole('button', { name: 'Replace', exact: true });
    const all = page.getByRole('button', { name: 'Replace All' });
    await expect(replace).toBeDisabled();
    await expect(all).toBeDisabled();
    await page.keyboard.type('zcat');
    await expect(count(page)).toHaveText('Result 1 of 4');
    await page.getByRole('textbox', { name: 'Replace with' }).fill('zdog');
    await replace.click();
    await expect(count(page), 'on to the next').toHaveText('Result 1 of 3');
    expect(await selected(page)).toBe('ZCAT');
    await all.click();
    const done = page.locator('.nge-navigation__done');
    await expect(done).toContainText('All done!');
    await expect(done).toContainText("'zcat' was replaced with 'zdog' in 3 places.");
    await expect(highlights(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('zdog one\nZDOG two\nZdog three\nzdog four');

    /* Undo from the document: all three at once, then the first one. */
    await expect(box(page), 'the button is off, the box has the focus').toBeFocused();
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+z');
    expect(await documentText(page)).toBe('zdog one\nZCAT two\nZcat three\nzcat four');
    await page.keyboard.press('Control+z');
    expect(await documentText(page)).toBe('zcat one\nZCAT two\nZcat three\nzcat four');
});

test('review mode records what is replaced', async ({ page }) => {
    await boot(page);
    await open(page, 'zcat one\nzcat two\nzcat three');
    await setTracking(page, true);
    await page.keyboard.press('Control+h');
    await page.keyboard.type('zcat');
    await expect(count(page)).toHaveText('Result 1 of 3');
    await page.getByRole('textbox', { name: 'Replace with' }).fill('zdog');
    await page.getByRole('button', { name: 'Replace All' }).click();
    await expect(page.locator('.nge-navigation__done')).toContainText('in 3 places.');
    await expect(reviewRows(page), 'one card for each replacement').toHaveCount(3);
    await decideAll(page, 'Reject');
    expect(await documentText(page)).toBe('zcat one\nzcat two\nzcat three');
});

test('Arabic: the kashida and the harakat do not hide a word', async ({ page }) => {
    await boot(page);
    await open(page, 'كتاب جديد\nالكتاب هنا\nكِتَاب\nكتـــاب\nأحمد');
    await page.keyboard.press('Control+f');
    await page.keyboard.type('كتاب');
    await expect(count(page)).toHaveText('Result 1 of 4');
    await expect(rows(page).locator('b')).toHaveText(['كتاب', 'كتاب', 'كِتَاب', 'كتـــاب']);
    await expect(rows(page).first()).toHaveAttribute('dir', 'rtl');
    await expect(highlights(page)).toHaveCount(3);
    for (const b of await boxes(highlights(page))) expect(b.width).toBeGreaterThan(10);

    const option = (name: string | RegExp): Locator =>
        page.getByRole('menuitemcheckbox', { name });
    await page.getByRole('button', { name: 'Search options' }).click();
    await option('Match Arabic harakat').click();
    await expect(count(page)).toHaveText('Result 1 of 3');
    await box(page).click();
    await page.keyboard.press('Control+a');
    await page.keyboard.type('احمد');
    await expect(count(page)).toHaveText('No results');
    await page.getByRole('button', { name: 'Search options' }).click();
    await option(/as the same/).click();
    await expect(count(page)).toHaveText('Result 1 of 1');
});

test('a match in a header or a footnote is entered', async ({ page }) => {
    await boot(page);
    await open(page, 'The zcat of the text');
    const at = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 8 };
    await dispatch(page, { type: 'INSERT_FOOTNOTE', at });
    await dispatch(page, { type: 'INSERT_TEXT', at: undefined, text: 'zcat below' });
    await dispatch(page, { type: 'EXIT_HEADER_FOOTER' });
    await dispatch(page, { type: 'ENTER_HEADER_FOOTER', page: 0, area: 'Header' });
    await dispatch(page, { type: 'INSERT_TEXT', at: undefined, text: 'zcat above' });
    await dispatch(page, { type: 'EXIT_HEADER_FOOTER' });
    await page.keyboard.press('Control+Home');

    await page.keyboard.press('Control+f');
    await page.keyboard.type('zcat');
    await expect(count(page)).toHaveText('Result 1 of 3');
    await expect(rows(page).locator('.nge-navigation__area')).toHaveText(['Header', 'Footnote']);
    await expect(highlights(page)).toHaveCount(2);
    const drawn = await boxes(highlights(page), true);
    const story = (): Promise<string | undefined> =>
        dispatch(page, {
            type: 'GO_TO_MATCH',
            query: { text: 'zcat' },
            to: { type: 'FROM_SELECTION' },
        }).then((evt) => evt.editing_story?.area as string | undefined);
    for (const [n, area] of [
        [2, 'Header'],
        [3, 'Footnote'],
    ] as const) {
        await page.keyboard.press('Enter');
        await expect(count(page)).toHaveText(`Result ${n} of 3`);
        await settle(page);
        const at = await selection(page);
        expect(drawn.some((b) => near(b, at)), `${area}: ${JSON.stringify([at, drawn])}`).toBe(true);
        expect(await story()).toBe(area);
    }
    await page.keyboard.press('Enter');
    await expect(count(page)).toHaveText('Result 1 of 3');
    expect(await story(), 'back in the text').toBeUndefined();
});

/* The reply comes before the cards of the new pages: the main thread is
 * slowed down so that it always does, and the view must still end with the
 * whole match in it (the first scroll goes by an estimate, 34 px off here and
 * a page off in a long book). */
test('a match far below the pages laid out is reached and shown', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    const lines = Array.from({ length: 2000 }, (_, i) => `Line ${i + 1} of a long text`);
    lines[1900] = 'Here is the needle';
    await open(page, lines.join('\n'));
    const pages = page.locator('.editor-page');
    expect(await pages.count(), 'laid out as far as the window').toBeLessThan(20);
    await page.keyboard.press('Control+f');
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Emulation.setCPUThrottlingRate', { rate: 20 });
    await page.keyboard.type('needle');
    await expect(count(page)).toHaveText('Result 1 of 1', { timeout: 60_000 });
    await cdp.send('Emulation.setCPUThrottlingRate', { rate: 1 });
    expect(await pages.count()).toBeGreaterThan(38);
    const view = await page.locator('.editor-viewport').boundingBox();
    const bottom = view!.y + view!.height;
    await expect
        .poll(async () => {
            const [at] = await boxes(page.locator('.selection-rect'));
            return at === undefined ? undefined : at.y > view!.y && at.y + at.height < bottom - 16;
        }, 'the match is in view, not at its very edge')
        .toBe(true);
});

/* The race: letters and Enter reach the pane before any search is answered.
 * The end must be what slow typing gives: "ca" finds the "car" the search
 * starts at, "cat" moves on from there, and each Enter takes one step. */
test('typing faster than the searches come back ends on the same match', async ({ page }) => {
    await boot(page);
    await open(page, 'car cat\ncat\ncat\ncat');
    await page.keyboard.press('Control+f');
    await expect(box(page)).toBeFocused();
    await burst(page, [
        { into: BOX, text: 'cat' },
        { into: BOX, press: 'Enter' },
        { into: BOX, press: 'Enter' },
    ]);
    await expect(count(page)).toHaveText('Result 3 of 4');
    await expect(rows(page)).toHaveCount(4);
    await expect(highlights(page)).toHaveCount(3);
    /* More letters while the list is on its way: the newest text counts. */
    await burst(page, [
        { into: BOX, press: 'Enter' },
        { into: BOX, text: 'x' },
    ]);
    await expect(count(page)).toHaveText('No results');
    await expect(highlights(page)).toHaveCount(0);
});

test('a protected document is searched, and says why it cannot be replaced in', async ({
    page,
}) => {
    await boot(page);
    const bytes = [
        ...readFileSync(
            fileURLToPath(new URL('./fixtures/readonly_protected.docx', import.meta.url)),
        ),
    ];
    const reply = await page.evaluate(
        async (bytes) =>
            (
                await (window as any).__dispatch({
                    type: 'OPEN_DOCUMENT',
                    bytes: new Uint8Array(bytes),
                    format: 'docx',
                    name: 'protected.docx',
                })
            ).type,
        bytes,
    );
    expect(reply).toBe('DOCUMENT_LOADED');
    await page.keyboard.press('Control+h');
    await page.keyboard.type('e');
    await expect(count(page)).toHaveText(/Result 1 of/);
    for (const name of ['Replace', 'Replace All']) {
        const button = page.getByRole('button', { name, exact: true });
        await expect(button).toBeDisabled();
        await expect(button).toHaveAttribute('title', /protected/i);
    }
});

test('going to a heading lays out the way to it, not the whole document', async ({ page }) => {
    await boot(page);
    const text = (n: number) => Array.from({ length: n }, (_, i) => `<p>Text ${i}</p>`).join('');
    await open(page, `<h1>One</h1>${text(600)}<h1>Two</h1>${text(4000)}<h1>Three</h1>`, 'html');
    const counter = page.getByRole('button', { name: /Go to page$/ });
    await expect(counter, 'only the top is laid out').toHaveText(/^Page 1 of \d+\+$/);
    await page.getByRole('button', { name: 'Find', exact: true }).click();
    await page.getByRole('tab', { name: 'Headings' }).click();
    const two = page.getByRole('list', { name: 'Headings' }).getByRole('button').nth(1);
    await two.click();
    await expect(two).toHaveAttribute('aria-current', 'location');
    await expect(page.locator('.caret')).toBeInViewport();
    await expect(counter).toHaveText(/^Page [1-9]\d of \d+\+$/);
});

test('a click on the text of the pane keeps the focus in it', async ({ page }) => {
    await boot(page);
    await open(page, 'one two');
    await page.keyboard.press('ControlOrMeta+f');
    await page.keyboard.type('two');
    await expect(count(page)).toHaveText('Result 1 of 1');
    await count(page).click();
    await page.keyboard.press('Escape');
    await expect(pane(page)).toHaveCount(0);
    await page.keyboard.type('three');
    expect(await documentText(page)).toBe('one three');
});

test('the Headings tab lists the headings and goes to them', async ({ page }) => {
    await boot(page);
    const filler = Array.from({ length: 1500 }, (_, i) => `<p>Text ${i}</p>`).join('');
    await open(
        page,
        `<h1>Introduction</h1><p>Some text</p><h2>Scope</h2><p>More</p>${filler}<h1>The end</h1><p>Last</p>`,
        'html',
    );
    await page.getByRole('button', { name: 'Find', exact: true }).click();
    await page.getByRole('tab', { name: 'Headings' }).click();
    const list = page.getByRole('list', { name: 'Headings' }).getByRole('button');
    const wide = (await pane(page).boundingBox())!.width;
    await expect(list).toHaveText(['Introduction', 'Scope', 'The end']);
    await expect(list.nth(0)).toHaveAttribute('aria-current', 'location');
    const [one, two] = await boxes(list.locator('span'));
    expect(two!.x, 'a level further in').toBeGreaterThan(one!.x + 5);

    await list.nth(1).click();
    await expect(list.nth(1)).toHaveAttribute('aria-current', 'location');
    /* Past the pages laid out so far. */
    await list.nth(2).click();
    await expect(list.nth(2)).toHaveAttribute('aria-current', 'location');
    const view = await page.locator('.editor-viewport').boundingBox();
    await expect
        .poll(async () => {
            const [at] = await boxes(page.locator('.caret'));
            return at !== undefined && at.y > view!.y && at.y < view!.y + view!.height;
        }, 'the heading is in view')
        .toBe(true);

    await page.getByRole('textbox', { name: 'Search headings' }).fill('SCO');
    await expect(list).toHaveText(['Scope']);
    await page.getByRole('tab', { name: 'Find' }).click();
    await expect(count(page)).toHaveText('1 result');
    expect((await pane(page).boundingBox())!.width, 'the page stays put').toBe(wide);
    await page.getByRole('tab', { name: 'Headings' }).click();
    /* The document's own keys go on at the heading. */
    await list.first().click();
    await page.keyboard.press('Escape');
    await page.keyboard.type('Our ');
    expect((await documentText(page)).split('\n')[2]).toBe('Our Scope');
});

/* Issue #1291. */
test('after a click on a heading one types there, the pane stays; the keys stay in the list', async ({
    page,
}) => {
    await boot(page);
    await open(page, '<h1>Introduction</h1><p>Text</p><h1>Scope</h1><p>More</p>', 'html');
    await page.getByRole('button', { name: 'Find', exact: true }).click();
    await page.getByRole('tab', { name: 'Headings' }).click();
    const list = page.getByRole('list', { name: 'Headings' }).getByRole('button');
    await list.nth(1).click();
    /* At once: the letters wait behind the way to the heading. */
    await page.keyboard.type('Our ');
    await expect(list).toHaveText(['Introduction', 'Our Scope']);
    expect(await documentText(page)).toBe('Introduction\nText\nOur Scope\nMore');

    await list.nth(1).focus();
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('Enter');
    await expect(list.nth(0)).toHaveAttribute('aria-current', 'location');
    await expect(list.nth(0), 'the keys stay in the list').toBeFocused();
});
