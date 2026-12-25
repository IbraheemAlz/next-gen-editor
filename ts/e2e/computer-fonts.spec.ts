import { expect, test, type BrowserContext, type Page } from '@playwright/test';
import { cairoComesLater } from './helpers/cairo';
import { boot, settle } from './helpers/editor';
import { crash, snapshotted } from './helpers/event-log';
import { openFile } from './helpers/files';
import { caretBox } from './helpers/images';
import { collectionOf, documentIn, madeFont } from './helpers/made-font';

/* Issue #907 - the fonts of this computer. Nobody can answer the browser's own
 * question here (`playwright.config.ts` leaves the API out), so the page gets a
 * stand-in of it: one file with two fonts, as a computer keeps them. */

const FAMILY = 'House & Co';
const fontList = (page: Page) => page.getByRole('combobox', { name: 'Font family' });
const bar = (page: Page) => page.locator('[data-kind="replaced-fonts"]');
const onComputer = (page: Page) =>
    fontList(page).locator('optgroup[label="On this computer"] option').allInnerTexts();

/** The browser remembers the answer, for every tab. */
async function withComputerFonts(context: BrowserContext): Promise<void> {
    const file = collectionOf([
        madeFont({ family: 'Yard', wide: 1.1 }),
        madeFont({ family: FAMILY }),
    ]).toString('base64');
    await context.addInitScript(
        ({ file, families }) => {
            const allowed = () => localStorage.getItem('test.fonts') === 'yes';
            const query = navigator.permissions.query.bind(navigator.permissions);
            navigator.permissions.query = async (what) =>
                (what.name as string) === 'local-fonts'
                    ? (Object.assign(new EventTarget(), {
                          state: allowed() ? 'granted' : 'prompt',
                      }) as unknown as PermissionStatus)
                    : query(what);
            const blob = async () => (await fetch(`data:font/collection;base64,${file}`)).blob();
            Object.assign(window, {
                queryLocalFonts: async () => {
                    if (!allowed() && !navigator.userActivation.isActive) {
                        throw new DOMException('not from a click', 'SecurityError');
                    }
                    localStorage.setItem('test.fonts', 'yes');
                    return families.map((family) => ({
                        family,
                        fullName: `${family} Regular`,
                        postscriptName: `${family.replace(/[^A-Za-z0-9]/g, '')}-Regular`,
                        style: 'Regular',
                        blob,
                    }));
                },
            });
        },
        { file, families: [FAMILY, 'Yard'] },
    );
}

async function lineWidth(page: Page): Promise<number> {
    await settle(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Home');
    await settle(page);
    const from = (await caretBox(page))!.x;
    await page.keyboard.press('End');
    await settle(page);
    return (await caretBox(page))!.x - from;
}

test('a document finds its font on this computer, after one question for all', async ({
    page,
    context,
}) => {
    await withComputerFonts(context);
    await boot(page);
    await expect(bar(page), 'nothing to ask for').toHaveCount(0);
    await openFile(page, documentIn(FAMILY));
    const substitute = await lineWidth(page);
    await expect(bar(page)).toContainText(`This document uses “${FAMILY}”, shown with other fonts`);
    expect(await onComputer(page)).toEqual([]);

    await bar(page).getByRole('button', { name: "Use this computer's fonts" }).click();
    await expect(bar(page)).toHaveCount(0);
    await expect.poll(() => onComputer(page)).toEqual([FAMILY, 'Yard ·']);
    const own = await lineWidth(page);
    expect(own / substitute, 'its own letters, out of a file of two').toBeCloseTo(1.4, 1);

    await page.keyboard.press('ControlOrMeta+a');
    await fontList(page).selectOption('yard');
    expect((await lineWidth(page)) / substitute, 'picked from the list').toBeCloseTo(1.1, 1);
    await expect(fontList(page)).toHaveValue('yard');
    await snapshotted(page);
    await crash(page);
    expect((await lineWidth(page)) / substitute, 'after a crash').toBeCloseTo(1.1, 1);

    const later = await context.newPage();
    await boot(later);
    await openFile(later, documentIn(FAMILY));
    expect(await lineWidth(later), 'the next one, without a question').toBeCloseTo(own, 1);
    await expect(bar(later)).toHaveCount(0);
});

test('a question put aside is not asked again for the same font', async ({ page, context }) => {
    await withComputerFonts(context);
    await cairoComesLater(page);
    await boot(page);
    await openFile(page, documentIn(FAMILY));
    await page.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await expect(bar(page)).toHaveCount(0);
    /* A font that comes has the engine name again what is missing. */
    await fontList(page).selectOption('cairo');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.insertText('كلمة');
    await settle(page);
    await expect(bar(page)).toHaveCount(0);
    await openFile(page, documentIn(FAMILY));
    await settle(page);
    await expect(bar(page), 'nor by the next document').toHaveCount(0);
    await openFile(page, documentIn('Barn'));
    await expect(bar(page)).toContainText('“Barn”');
});
