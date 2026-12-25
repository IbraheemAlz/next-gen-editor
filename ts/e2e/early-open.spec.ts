/* Issue #906 — a document opened while the editor is still loading stays.
 *
 * The boot downloads its fonts and then shows its start page. A document
 * opened in that time (a file dropped on the loading screen, a host that
 * opens one right after mounting) was opened, reported as opened, and then
 * replaced by the start page: no error, and the text was gone. The shell now
 * asks the client whether the engine holds a document and gives that
 * document the layout settings instead; and while the loading screen is up
 * the shell behind it is `inert`.
 *
 * Every test holds the font files back, so "while the editor is loading" is
 * a state and not a race. What shows the document is read from the engine:
 * the accessibility mirror, the page card's size (device scale), the page's
 * ink (`probePageInk`, worker-side; headless Chrome composites no canvas) and
 * the caret at the end of the line, which moves with the font. */
import { test, expect, type Page } from '@playwright/test';
import { documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';

const TEXT = 'Opened while the editor was loading';
const DOCX = [
    ...storedDocx(documentXml(`<w:p><w:r><w:t>${TEXT}</w:t></w:r></w:p>`)),
];

type Client = {
    holdsDocument: boolean;
    lastRecovery?: { layoutRestored: boolean };
    forceTrap(): void;
    openDocument(b: Uint8Array, format: string, name: string): Promise<{ type: string }>;
    probePageInk(): Promise<Record<number, number>>;
};
type Hooks = { __engineClient: Client; __early?: Promise<string> };

const mirror = (page: Page) => page.locator('.a11y-mirror p');

/** Load the page with every font file held back; resolves on the loading
 *  screen, with the engine started. */
async function loadWithHeldFonts(page: Page): Promise<() => void> {
    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => (release = resolve));
    await page.route('**/fonts/*.ttf', async (route) => {
        await held;
        await route.continue();
    });
    /* The page counts as loaded once the font of its own words is there. */
    await page.goto('/', { waitUntil: 'commit' });
    await page.waitForFunction(() => (window as any).__engineReady === true);
    await expect(page.locator('.boot-overlay')).toBeVisible();
    return release;
}

async function bootFinished(page: Page): Promise<void> {
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await expect(page.locator('.boot-overlay')).toHaveCount(0);
    await settle(page);
}

/** Drop the file on whatever covers the page, as a user does. */
async function dropFile(page: Page, target: string): Promise<void> {
    const dataTransfer = await page.evaluateHandle((bytes) => {
        const dt = new DataTransfer();
        dt.items.add(new File([new Uint8Array(bytes)], 'early.docx'));
        return dt;
    }, DOCX);
    await page.locator(target).dispatchEvent('drop', { dataTransfer });
}

/** The caret's page-local x after End: where the line ends in its font. */
async function lineEnd(page: Page): Promise<number> {
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    await settle(page);
    return page.locator('.caret').evaluate((el) => (el as HTMLElement).offsetLeft);
}

const ink = (page: Page): Promise<number> =>
    page.evaluate(async () => (await (window as unknown as Hooks).__engineClient.probePageInk())[0] ?? 0);

/** The dropped document is on screen, at its size, in its font, editable. */
async function expectTheDocument(page: Page): Promise<void> {
    await expect(mirror(page)).toHaveText([TEXT]);
    const card = (await page.locator('.editor-page').first().boundingBox())!;
    expect(Math.round(card.width), 'an A4 page at 100 %').toBe(794);
    expect(await ink(page), 'the page is painted').toBeGreaterThan(200);

    /* The loading screen left the typing focus with the document. */
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();
    await page.keyboard.type('Yes. ');
    expect(await documentText(page)).toBe(`Yes. ${TEXT}`);
    const end = await lineEnd(page);
    /* The same file opened in the running editor ends its line at the same
       place: the early one got the same fonts and layout settings. */
    await dropFile(page, '.editor-viewport');
    /* The typed "Yes. " is not saved, so the editor asks first (#399). */
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect(mirror(page)).toHaveText([TEXT]);
    await settle(page);
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('Yes. ');
    expect(await lineEnd(page)).toBe(end);
}

test('a file dropped on the loading screen is the document the editor starts with', async ({
    page,
}) => {
    const release = await loadWithHeldFonts(page);
    await dropFile(page, '.boot-overlay');
    /* The engine has it, long before it can paint it. */
    await expect(mirror(page)).toHaveText([TEXT]);
    release();
    await bootFinished(page);
    await expectTheDocument(page);
});

test('a host that opens a file right after mounting keeps it', async ({ page }) => {
    /* The first task after the shell created its client: the client is still
       reading what the last session left behind, and no engine exists. */
    await page.addInitScript((bytes) => {
        let client: Client | undefined;
        Object.defineProperty(window, '__engineClient', {
            configurable: true,
            get: () => client,
            set: (created: Client) => {
                client = created;
                setTimeout(() => {
                    (window as unknown as Hooks).__early = created
                        .openDocument(new Uint8Array(bytes), 'docx', 'host.docx')
                        .then(
                            (evt) => evt.type,
                            (e: Error) => `rejected: ${e.message}`,
                        );
                });
            },
        });
    }, DOCX);
    const release = await loadWithHeldFonts(page);
    expect(await page.evaluate(() => (window as unknown as Hooks).__early)).toBe('DOCUMENT_LOADED');
    release();
    await bootFinished(page);
    await expectTheDocument(page);
});

test('an engine crash while the fonts load brings the opened document back', async ({ page }) => {
    const release = await loadWithHeldFonts(page);
    await dropFile(page, '.boot-overlay');
    await expect(mirror(page)).toHaveText([TEXT]);
    await settle(page);

    const client = () =>
        page.evaluate(() => {
            const c = (window as unknown as Hooks).__engineClient;
            return { holds: c.holdsDocument, layout: c.lastRecovery?.layoutRestored };
        });
    await page.evaluate(() => (window as unknown as Hooks).__engineClient.forceTrap());
    /* The document, and still no layout settings: nothing had sent them. */
    await expect.poll(client).toEqual({ holds: true, layout: false });
    await expect(page.locator('.boot-overlay')).toBeVisible();
    release();
    await page.waitForFunction(() => (window as any).__recovered === true);
    await bootFinished(page);
    await expect(mirror(page)).toHaveText([TEXT]);
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();
    await page.keyboard.type('Yes. ');
    expect(await documentText(page)).toBe(`Yes. ${TEXT}`);

    /* A crash later on finds the layout settings in the session. */
    await page.evaluate(() => {
        (window as any).__recovered = false;
        (window as unknown as Hooks).__engineClient.forceTrap();
    });
    await page.waitForFunction(() => (window as any).__recovered === true);
    await bootFinished(page);
    expect(await client()).toEqual({ holds: true, layout: true });
    await expect(mirror(page)).toHaveText([`Yes. ${TEXT}`]);
    expect(await ink(page)).toBeGreaterThan(200);
});

test('behind the loading screen no key and no Tab reaches the editor', async ({ page }) => {
    const release = await loadWithHeldFonts(page);
    const focused = () =>
        page.evaluate(() => document.activeElement?.closest('.nge-shell') !== null);
    expect(await focused()).toBe(false);
    for (let i = 0; i < 3; i++) {
        await page.keyboard.press('Tab');
        expect(await focused(), `Tab ${i + 1}`).toBe(false);
    }
    await page.keyboard.type('typed blind');
    release();
    await bootFinished(page);
    /* The start page, untouched; and now typing reaches it. */
    await expect(mirror(page)).toHaveText(['Hello world مرحبا بالعالم']);
    await page.keyboard.type('Now ');
    expect(await documentText(page)).toBe('Now Hello world مرحبا بالعالم');
});
