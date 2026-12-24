import { expect, test, type Page } from '@playwright/test';
import { openTab, ribbonTool, settle, sizeDocument } from './helpers/editor';
import {
    at,
    blank,
    ink,
    keys,
    oneStep,
    place,
    sameAfterReopening,
    spoken,
    type,
    withPictures,
    xmlOf,
} from './helpers/arabic';

/* An Arabic document from the first word to the printed page, part 3: what the
 * letters look like when a part of a word, or of a line in two scripts, gets
 * another look. */

test.beforeEach(({ page }) => {
    test.setTimeout(90_000);
    return withPictures(page);
});

const press = async (
    page: Page,
    tab: Parameters<typeof ribbonTool>[1],
    name: string | RegExp,
): Promise<void> => {
    await (await ribbonTool(page, tab, name)).click();
    await settle(page);
};

/** A light grey page. On a white one every letter is copied onto the page box
 *  by box and wipes what a neighbour put there (#900); on a coloured one the
 *  letters are blended, and whole. */
async function greyPage(page: Page): Promise<void> {
    await press(page, 'Layout', 'Page color');
    await page.getByRole('menuitemradio', { name: 'White, Background 1, Darker 5%' }).click();
    await settle(page);
}

/** How much ink the page's picture has in the place of `word`. */
const black = async (page: Page, text: string, word: string): Promise<number> => {
    const box = await place(page, 0, text, word);
    return (await ink(page, box)).reduce((sum, shape) => sum + shape.black, 0);
};

test.fixme('#900: السلام keeps its alef on a white page', async ({ page }) => {
    /* The last one has no لا and is whole today. */
    const words = ['السلام', 'بلاد', 'ثلاثة', 'كلام', 'مدينة'];
    const text = words.join(' ');
    await blank(page);
    await type(page, text);
    await sizeDocument(page, 26);
    const white: number[] = [];
    for (const word of words) white.push(await black(page, text, word));
    await greyPage(page);
    for (const [i, word] of words.entries()) {
        const whole = await black(page, text, word);
        expect(white[i]! / whole, `the ink of «${word}»: ${white[i]} of ${whole}`).toBeGreaterThan(0.95);
    }
});

test('half a word in another look stays joined to the other half', async ({ page }) => {
    const looks: Record<string, () => Promise<void>> = {
        bold: () => keys(page, 'Control+b'),
        italic: () => keys(page, 'Control+i'),
        underline: () => keys(page, 'Control+u'),
        struck: () => press(page, 'Home', /^Strike/),
        highlighted: async () => {
            await press(page, 'Home', 'Highlight colour');
            await page.getByRole('gridcell', { name: '#ffff00' }).click();
        },
        red: async () => {
            await press(page, 'Home', 'Text colour');
            await page.getByRole('gridcell', { name: '#ff0000' }).click();
        },
        bigger: () => press(page, 'Home', 'Grow font'),
        /* Raised letters stand apart: only the step and the file count. */
        raised: () => press(page, 'Home', 'Superscript'),
    };
    /* Every letter of it joins both ways. */
    const word = 'تفصيلية';
    await blank(page);
    await type(page, Object.keys(looks).map(() => word).join('\n'));
    await sizeDocument(page, 26);
    await greyPage(page);
    for (const [i, [name, look]] of Object.entries(looks).entries()) {
        const line = await place(page, i, word, word);
        expect((await ink(page, line)).length, 'the plain word is one shape').toBe(1);
        await place(page, i, word, word.slice(2, 4));
        await oneStep(page, look);
        expect(await at(page, word), `${name}: the letters stay selected`).toBe('تف[صي]لية');
        if (name === 'raised') continue;
        const now = await place(page, i, word, word);
        expect((await ink(page, now)).length, `half of the word ${name}: still one shape`).toBe(1);
    }
    await sameAfterReopening(page);
});

test('a link over a half word and over two scripts: what is typed behind it is plain', async ({
    page,
}) => {
    const link = async (address: string): Promise<void> => {
        await press(page, 'Insert', 'Link');
        const box = page.getByRole('dialog').getByLabel('Address');
        await box.fill(address);
        await box.press('Enter');
        await settle(page);
    };
    const linked = async (): Promise<string[]> =>
        ((await xmlOf(page)).match(/<w:hyperlink.*?<\/w:hyperlink>/g) ?? []).map((l) =>
            l.replace(/<[^>]*>/g, ''),
        );
    const text = 'زوروا موقعنا Word الجديد';
    await blank(page);
    await type(page, text);
    await place(page, 0, text, 'قع');
    await oneStep(page, () => link('example.com'));
    expect(await linked()).toEqual(['قع']);
    await keys(page, 'End');
    await type(page, '\nزوروا موقعنا Word');
    await place(page, 1, 'زوروا موقعنا Word', 'موقعنا Word');
    await oneStep(page, () => link('https://example.com/report'));
    expect(await linked()).toEqual(['قع', 'موقعنا Word']);
    await keys(page, 'End');
    await type(page, ' ثم اتصلوا.');
    expect(await linked(), 'the words behind the link are not of it').toEqual(['قع', 'موقعنا Word']);
    expect(await spoken(page)).toEqual([`rtl: ${text}`, 'rtl: زوروا موقعنا Word ثم اتصلوا.']);
    await sameAfterReopening(page);
});

test('one font and one size for a line in two scripts reach both; a word can have its own', async ({
    page,
}) => {
    const font = async (name: string): Promise<void> => {
        await openTab(page, 'Home');
        const box = page.getByLabel('Font family');
        /* A family that is still to be loaded carries a mark behind its name. */
        const value = await box.evaluate(
            (el: HTMLSelectElement, name) =>
                [...el.options].find((o) => o.label.replace(/ ·$/, '') === name)!.value,
            name,
        );
        await box.selectOption(value);
        await settle(page);
    };
    const size = async (pt: string): Promise<void> => {
        const box = await ribbonTool(page, 'Home', 'Font size (pt)', 'spinbutton');
        await box.fill(pt);
        await box.press('Enter');
        await settle(page);
    };
    const text = 'كتاب Word جديد 2024';
    await blank(page);
    await type(page, text);
    await keys(page, 'Control+a');
    await oneStep(page, () => font('Cairo'));
    await oneStep(page, () => size('20'));
    await place(page, 0, text, 'Word');
    await oneStep(page, () => font('Gelasio'));
    await place(page, 0, text, 'جديد');
    await oneStep(page, () => size('28'));

    const runs = ((await xmlOf(page)).match(/<w:r>.*?<\/w:r>/g) ?? []).map((run) => ({
        text: run.replace(/<[^>]*>/g, ''),
        latin: /w:ascii="([^"]*)"/.exec(run)?.[1],
        arabic: /w:cs="([^"]*)"/.exec(run)?.[1],
        sizes: [/<w:sz w:val="(\d+)"/.exec(run)?.[1], /<w:szCs w:val="(\d+)"/.exec(run)?.[1]],
    }));
    expect(runs.map((r) => r.text).join('')).toBe(text);
    for (const run of runs) {
        const family = run.text === 'Word' ? 'Gelasio' : 'Cairo';
        expect([run.latin, run.arabic], `the font of «${run.text}»`).toEqual([family, family]);
        const half = run.text === 'جديد' ? '56' : '40';
        expect(run.sizes, `the size of «${run.text}»`).toEqual([half, half]);
    }
    await sameAfterReopening(page);
});

test('the painter from an English word to an Arabic one, then Clear all formatting: the line stays right', async ({
    page,
}) => {
    const text = 'الفقرة العربية هنا.';
    await blank(page);
    await type(page, `${text}\n`);
    await press(page, 'Home', 'Left to right');
    await type(page, 'English here');
    const word = await place(page, 0, text, 'العربية');
    await place(page, 1, 'English here', 'English');
    await keys(page, 'Control+b', 'Control+i');
    await press(page, 'Home', 'Format Painter');
    const canvas = (await page.locator('.editor-page canvas').first().boundingBox())!;
    const y = canvas.y + (word.top + word.bottom) / 2;
    await oneStep(page, async () => {
        await page.mouse.move(canvas.x + word.right - 1, y);
        await page.mouse.down();
        await page.mouse.move(canvas.x + word.left + 1, y, { steps: 6 });
        await page.mouse.up();
        await settle(page);
    });
    const painted = async (): Promise<string[]> =>
        ((await xmlOf(page)).match(/<w:r>.*?<\/w:r>/g) ?? [])
            .filter((run) => /[\u0600-\u06ff]/.test(run))
            .map((run) => `${/<w:rtl\/>/.test(run) ? 'rtl' : ''} ${/<w:bCs\/>/.test(run) ? 'bold' : ''} ${run.replace(/<[^>]*>/g, '')}`);
    expect(await painted()).toEqual(['rtl  الفقرة ', 'rtl bold العربية', 'rtl   هنا.']);
    await place(page, 0, text, text);
    await oneStep(page, () => press(page, 'Home', 'Clear all formatting'));
    expect(await painted()).toEqual([`rtl  ${text}`]);
    expect(await spoken(page)).toEqual([`rtl: ${text}`, 'ltr: English here']);
    await sameAfterReopening(page);
});
