import { expect, test, type Page } from '@playwright/test';
import { ribbonTool, settle } from './helpers/editor';
import { blank, caret, ink, keys, picture, times, type, withPictures } from './helpers/arabic';
import { pickTableSize } from './helpers/tables';

/* Issue #508 - somebody saw text stand above a full stop instead of beside it.
 * Typed letter by letter into every place text goes in, with the zoom changed
 * on the way; after every key the picture of the page is read: the line is
 * longer by the new letter, and all of it stands at one height. */

const press = async (
    page: Page,
    tab: Parameters<typeof ribbonTool>[1],
    name: string | RegExp,
): Promise<void> => {
    await (await ribbonTool(page, tab, name)).click();
    await settle(page);
};

const PLACES: Record<string, (page: Page) => Promise<void>> = {
    'the page': async () => {},
    'a cell': (page) => pickTableSize(page, 3, 2),
    'the header': (page) => press(page, 'Insert', 'Edit header'),
    'the footer': async (page) => {
        await press(page, 'Insert', 'Edit header');
        await press(page, 'Header & Footer', 'Edit footer');
    },
    'a footnote': (page) => press(page, 'References', 'Insert footnote'),
    'a text box': (page) => press(page, 'Insert', 'Insert text box'),
    'a list': (page) => press(page, 'Home', 'Numbered list'),
};

/** Letters that stand on the line, none below it. The last one turns the
 *  paragraph around: it comes behind the mixed one. */
const TEXTS = ['nu. iu .n. u', 'nu. دا. iu. ا', 'دا. ادا .د. ا'];

/** No letter of {@link TEXTS} takes more room, in px at 110 %. */
const WIDEST = 11;

interface Line {
    x: number;
    y: number;
    rtl: boolean;
}

/** Where the caret's line begins, and the way it goes on. The caret is at its
 *  end again then. */
async function begin(page: Page): Promise<Line> {
    await keys(page, 'Home');
    const { x, y } = (await caret(page))!;
    await keys(page, 'End');
    return { x, y, rtl: (await caret(page))!.x < x };
}

/** How long the picture shows the line of `typed`, whose letters all stand at
 *  one height. `number`: shapes the line begins with that are not typed. */
async function lengthOf(page: Page, line: Line, typed: string, number: number): Promise<number> {
    const { y, h } = (await caret(page))!;
    expect(Math.abs(y - line.y), `«${typed}» is one line`).toBeLessThan(h / 2);
    /* Behind a letter in Cairo the caret is as tall as the row of the table: the
    frame around the text is no letter. */
    const reach = typed.length * WIDEST + 4;
    const [left, right] = line.rtl ? [line.x - reach, line.x + 1] : [line.x - 1, line.x + reach];
    const box = { left, right, top: y + 2, bottom: y + h - 2 };
    const all = await ink(page, box);
    const shapes = line.rtl ? all.slice(0, all.length - number) : all.slice(number);
    const feet = shapes.map((shape) => shape.bottom);
    const spread = Math.max(...feet) - Math.min(...feet);
    expect(spread, `the feet of «${typed}»: ${feet.join(' ')}`).toBeLessThanOrEqual(2);
    return shapes.at(-1)!.right - shapes[0]!.left;
}

for (const [where, go] of Object.entries(PLACES)) {
    test(`a full stop stands beside the text in ${where}`, async ({ page }) => {
        test.setTimeout(240_000);
        await withPictures(page);
        await blank(page);
        await go(page);
        /* A note begins with its number, raised above the line. */
        const number = where === 'a footnote' ? 1 : 0;
        /* Latin letters alone are in the mixed text too. */
        const texts = where === 'the page' ? TEXTS : TEXTS.slice(1);
        for (const [n, text] of texts.entries()) {
            let [line, typed, length] = [{ x: 0, y: 0, rtl: false }, '', 0];
            for (const letter of text) {
                await type(page, letter);
                typed += letter;
                if (typed.length === 5) {
                    const name = n % 2 === 0 ? 'Zoom in' : 'Zoom out';
                    await page.locator('.nge-zoom').getByRole('button', { name }).click();
                    await settle(page);
                }
                if (typed.length === 1 || typed.length === 5) {
                    line = await begin(page);
                    length = 0;
                }
                /* A page is painted behind the answer to a key, on a busy
                machine well behind it. */
                let now = 0;
                await expect(async () => {
                    now = await lengthOf(page, line, typed, number);
                    const least = letter === ' ' ? length : length + 1;
                    expect(now, `«${typed}»: ${letter} is beside the rest`).toBeGreaterThanOrEqual(least);
                }).toPass({ timeout: 15_000 });
                length = now;
            }
            /* What the keys painted is what a page painted from nothing shows,
            and one of which a piece is painted again, cut through the letters. */
            const shown = (await picture(page))!;
            await page.evaluate(() => (window as any).__forceContextLoss(0, 'both'));
            expect((await picture(page))!.equals(shown), `«${text}», painted anew`).toBe(true);
            const { y, h } = (await caret(page))!;
            await page.evaluate(
                (dirty) => {
                    const viewport = { x: 0, y: 0, w: 2000, h: 3000 };
                    return (window as any).__dispatch({ type: 'REQUEST_PAINT', viewport, dirty });
                },
                { x: 0, y: Math.round(y + h / 3), w: Math.round(line.x + (line.rtl ? -h : h)), h: Math.round(h / 2) },
            );
            expect((await picture(page))!.equals(shown), `«${text}», a piece painted anew`).toBe(true);
            await times(page, 'Backspace', typed.length);
        }
    });
}
