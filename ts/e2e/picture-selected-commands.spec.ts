import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, burst, openTab, ribbonTool, settle, type BurstStep } from './helpers/editor';
import { crash } from './helpers/event-log';
import { GREEN, RED, clickRect, images, insertPng, waitForImages } from './helpers/images';
import { INSERTS, labelled } from './helpers/inserts';
import { outline, paragraphProps, savedXml } from './helpers/outline';

/* Issues #1024 / #903 — with a picture selected, the toolbar is about the
 * picture: what is put in goes behind it, a paragraph control changes its
 * paragraph, and it stays selected. The caret had been left in the first line,
 * out of sight; that is where all of it used to go.
 *
 * The click on the picture and the control are one task (`burst`), so nothing
 * the page hears from the engine can help. */

test.use({ viewport: { width: 1600, height: 1200 } });

const handles = (page: Page): Locator => page.locator('.image-handles');

/** `first`, then `be` + a picture + `hind`; the caret in front of `first`.
 *  Answers a click on the picture. */
async function start(page: Page): Promise<BurstStep[]> {
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('first');
    await page.keyboard.press('Enter');
    await page.keyboard.type('be');
    await insertPng(page, RED, { width: 60, height: 40 });
    const [picture] = await waitForImages(page, 1);
    await page.keyboard.type('hind');
    await page.keyboard.press('ControlOrMeta+Home');
    await settle(page);
    const { x, y, w, h } = picture!.rect;
    return [{ pointerdown: { x: x + w / 2, y: y + h / 2 } }, { pointerup: true }];
}

const clicks = (selectors: string[]): BurstStep[] => selectors.map((click) => ({ click }));

test.describe('goes behind the selected picture', () => {
    for (const [what, tab, how, after] of INSERTS) {
        test(what, async ({ page }) => {
            const press = await start(page);
            await openTab(page, tab);
            await burst(page, [...press, ...clicks(how)]);
            await settle(page);
            const made = ['first', ...after('be[picture]', 'hind')];
            expect(outline(await savedXml(page))).toEqual(made);
            await page.locator('textarea[data-nge-hidden-input]').focus();
            await page.keyboard.press('ControlOrMeta+z');
            await settle(page);
            expect(outline(await savedXml(page)), 'one step').toEqual(['first', 'be[picture]hind']);
        });
    }
});

/* Issue #965 - as Insert > Pictures does in Word for the web. */
test('a second picture takes the place of the selected one, in one step', async ({ page }) => {
    await burst(page, await start(page));
    await insertPng(page, GREEN, { width: 60, height: 30 });
    const height = async () => (await waitForImages(page, 1))[0]!.height_emu / 9525;
    await expect.poll(height).toBe(30);
    await expect(handles(page), 'the new one is selected').toHaveCount(1);
    expect(outline(await savedXml(page))).toEqual(['first', 'be[picture]hind']);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+z');
    await expect.poll(height).toBe(40);
    await expect(handles(page)).toHaveCount(1);
});

/** What a paragraph control leaves in the `pPr` of the picture's paragraph. */
const PARAGRAPH: ReadonlyArray<[string, RegExp]> = [
    ['Align center', /<w:jc w:val="center"\/>/],
    ['Right to left', /<w:bidi\/>/],
    ['Bulleted list', /<w:numPr>/],
    ['Increase indent', /<w:ind [^>]*w:(left|start)="720"/],
];

test.describe('is about the paragraph of the selected picture', () => {
    for (const [name, made] of PARAGRAPH) {
        test(name, async ({ page }) => {
            const press = await start(page);
            await openTab(page, 'Home');
            const before = await savedXml(page);
            await burst(page, [...press, ...clicks([labelled(name)])]);
            await settle(page);
            const xml = await savedXml(page);
            expect(paragraphProps(xml, 1)).toMatch(made);
            expect(paragraphProps(xml, 0), 'the line the caret was in').toBe(paragraphProps(before, 0));
            await expect(handles(page), 'still selected').toHaveCount(1);
            await page.locator('textarea[data-nge-hidden-input]').focus();
            await page.keyboard.press('ControlOrMeta+z');
            await settle(page);
            expect(paragraphProps(await savedXml(page), 1), 'undone').toBe(paragraphProps(before, 1));
            await expect(handles(page), 'selected as before').toHaveCount(1);
        });
    }

    test('the style menu, and what the buttons show', async ({ page }) => {
        const press = await start(page);
        await openTab(page, 'Home');
        const center = page.locator(labelled('Align center'));
        const styles = page.locator('.nge-styles__trigger');
        await expect(center).toHaveAttribute('aria-pressed', 'false');
        await burst(page, [...press, ...clicks([labelled('Align center')])]);
        await expect(center).toHaveAttribute('aria-pressed', 'true');
        /* The picture brought its own tab. */
        await openTab(page, 'Home');
        await styles.click();
        await page.getByRole('menuitemradio', { name: 'Heading 1' }).click();
        await expect(styles).toContainText('Heading 1');
        await expect(handles(page), 'still selected').toHaveCount(1);
        const xml = await savedXml(page);
        expect(paragraphProps(xml, 1)).toMatch(/<w:pStyle w:val="Heading1"\/>/);
        expect(paragraphProps(xml, 0)).not.toContain('w:pStyle');

        /* The first line again: the buttons follow the caret there. */
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('ArrowUp');
        await expect(center).toHaveAttribute('aria-pressed', 'false');
        await expect(styles).not.toContainText('Heading 1');
    });
});

test('a double click, a right click and a crash leave the picture selected', async ({ page }) => {
    await start(page);
    const { rect } = (await images(page))[0]!;
    await clickRect(page, rect, { clickCount: 2 });
    await settle(page);
    await expect(handles(page)).toHaveCount(1);
    await clickRect(page, rect, { button: 'right' });
    await settle(page);
    await expect(handles(page)).toHaveCount(1);
    await crash(page);
    await expect(handles(page)).toHaveCount(1);

    await (await ribbonTool(page, 'Insert', 'Horizontal line')).click();
    await settle(page);
    expect(outline(await savedXml(page))).toEqual(['first', 'be[picture][line]hind']);
});
