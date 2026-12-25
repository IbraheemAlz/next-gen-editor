import { expect, test, type Page } from '@playwright/test';
import { settle } from './helpers/editor';
import { at, blank, caret, keys, place, spoken, type } from './helpers/arabic';

/* Issue #1455: the mouse at the edge of a number or a Latin word in an Arabic
 * line, and of an Arabic word in an English one. The caret stands where the
 * mouse is, the next letter lands there, and a drag from one edge to the other
 * takes the word. As in every text field of the browser. */

/** The line, the word in it, and what is in front of the word on the page. */
const LINES: Array<[line: string, word: string, front: 'left' | 'right']> = [
    ['سعر 25 ريال', '25', 'right'],
    ['نشرت منظمة UNICEF تقريرا', 'UNICEF', 'right'],
    ['حصيلة عام 2026: استفاد منها', '2026', 'right'],
    ['قال «Google» معا', 'Google', 'right'],
    ['The word سلام means peace', 'سلام', 'left'],
];

type Spot = { x: number; y: number };

async function sheet(page: Page): Promise<Spot> {
    const box = (await page.locator('.editor-page').first().boundingBox())!;
    return { x: box.x, y: box.y };
}

test('the caret comes to the edge that is clicked, and the next letter lands there', async ({
    page,
}) => {
    await blank(page);
    for (const [line, word, front] of LINES) {
        /* The paragraph stays right-to-left when its Arabic is gone. */
        if (front === 'left') await blank(page);
        await type(page, line);
        const box = await place(page, 0, line, word);
        const origin = await sheet(page);
        const y = (box.top + box.bottom) / 2;
        const [before, behind] = line.split(word) as [string, string];
        for (const edge of ['left', 'right'] as const) {
            const letter = front === 'right' ? 'ن' : 'x';
            const typed = edge === front ? before + letter + word + behind : before + word + letter + behind;
            /* A little inside of the word and a little outside. */
            for (const by of [1.5, -1.5]) {
                const x = box[edge] + (edge === 'left' ? by : -by);
                await page.mouse.click(origin.x + x, origin.y + y);
                const what = `«${line}», the ${edge} edge of ${word}, ${by} px inside`;
                expect(Math.abs((await caret(page))!.x - box[edge]), what).toBeLessThan(3);
                await type(page, letter);
                expect((await spoken(page))[0]?.slice(5), what).toBe(typed);
                await keys(page, 'Control+z');
            }
        }
        await keys(page, 'Control+a', 'Backspace');
    }
});

test('a drag from one edge of the word to the other takes it, in both directions', async ({ page }) => {
    await blank(page);
    for (const [line, word] of LINES) {
        await type(page, line);
        const box = await place(page, 0, line, word);
        const origin = await sheet(page);
        const y = origin.y + (box.top + box.bottom) / 2;
        const [left, right] = [origin.x + box.left + 0.5, origin.x + box.right - 0.5];
        for (const [from, to] of [
            [left, right],
            [right, left],
        ] as const) {
            await page.mouse.move(from, y);
            await page.mouse.down();
            await page.mouse.move((from + to) / 2, y, { steps: 3 });
            await page.mouse.move(to, y, { steps: 3 });
            await page.mouse.up();
            await settle(page);
            expect(await at(page, line)).toBe(line.replace(word, `[${word}]`));
            /* The caret is gone from the page before the next press. */
            await keys(page, 'Control+Home');
        }
        await keys(page, 'Control+a', 'Backspace');
    }
});
