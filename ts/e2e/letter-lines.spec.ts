import { expect, test, type Locator, type Page } from '@playwright/test';
import { ribbonTool, settle, sizeDocument, styleTool } from './helpers/editor';
import {
    blank,
    file,
    ink,
    keys,
    oneStep,
    picture,
    place,
    sameAfterReopening,
    spoken,
    type,
    withPictures,
    xmlOf,
} from './helpers/arabic';
import { copied } from './helpers/clipboard';
import { readZipEntry } from './helpers/docx';
import { saveFile } from './helpers/files';
import { decide, reviewRows, setTracking } from './helpers/review';

/* Issues #1342 / #1208 / #912 — what is drawn at letters, from the Font dialog
 * to the picture of the page: a wavy line without a gap, lines in every kind
 * and colour, two lines through the text, a mark on every letter, kerning. */

test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

type Box = Awaited<ReturnType<typeof place>>;

/** A field of the Font dialog that is for text of every script. */
const field = (page: Page, name: string): Locator =>
    page.locator(`.nge-font-dialog [data-nge-field="${name}"]`);
const automatic = (page: Page): Locator =>
    page.getByRole('group', { name: 'Underline colour' }).getByRole('button', { name: 'Automatic' });
const color = (page: Page, name: string): Locator =>
    page.getByRole('group', { name: 'Underline colour' }).getByRole('button', { name });

/** The Font dialog, what `fill` does in it, OK. */
async function font(page: Page, fill: () => Promise<unknown>): Promise<void> {
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    await expect(page.locator('.nge-font-dialog')).toBeVisible();
    await fill();
    await page.locator('.nge-dialog__footer button', { hasText: 'Apply' }).click();
    await expect(page.locator('.nge-dialog__footer')).toHaveCount(0);
    await settle(page);
}
const underline = (page: Page, kind: string) =>
    font(page, () => field(page, 'underline').selectOption({ label: kind }));

/** For every column of `box` the rows of page 1 with ink in them. `high`: only
 *  so many, from the lowest one up, which is the line under letters that do not
 *  go below their foot. `red`: only what is red. */
async function rows(
    page: Page,
    box: Box,
    { high, red }: { high?: number; red?: boolean },
): Promise<number[][]> {
    const png = (await picture(page))!.toString('base64');
    return page.evaluate(
        async ([png, box, high, red]) => {
            const blob = await (await fetch(`data:image/png;base64,${png}`)).blob();
            const image = await createImageBitmap(blob);
            const pen = new OffscreenCanvas(image.width, image.height).getContext('2d')!;
            pen.drawImage(image, 0, 0);
            const [x, y] = [Math.round(box.left), Math.floor(box.top)];
            const [w, h] = [Math.round(box.right) - x, Math.ceil(box.bottom) - y];
            const { data } = pen.getImageData(x, y, w, h);
            const has = (i: number, j: number): boolean => {
                /* Red ink and black ink take the same away from the green. */
                const [r, g] = data.subarray((j * w + i) * 4);
                return g! < 150 && (!red || r! > 150);
            };
            const all = Array.from({ length: w }, (_, i) => i);
            let end = h - 1;
            while (end >= 0 && !all.some((i) => has(i, end))) end--;
            const from = high === undefined ? 0 : Math.max(0, end + 1 - high);
            const rows = Array.from({ length: end + 1 - from }, (_, j) => from + j);
            return all.map((i) => rows.filter((j) => has(i, j)));
        },
        [png, box, high, red] as const,
    );
}

/** How many steps `columns` make up and down, and that nothing is missing
 *  between two of them. */
function unbroken(columns: number[][], what: string): number {
    let turns = 0;
    let way = 0;
    for (const [i, now] of columns.entries()) {
        expect(now.length, `${what}: no ink in column ${i} of ${columns.length}`).toBeGreaterThan(0);
        const last = columns[i - 1];
        if (!last) continue;
        const gap = Math.max(now[0]! - last.at(-1)!, last[0]! - now.at(-1)!);
        expect(gap, `${what}: a gap at column ${i}`).toBeLessThanOrEqual(1);
        const step = Math.sign(now[0]! - last[0]!);
        if (step !== 0 && step !== way) {
            turns += 1;
            way = step;
        }
    }
    return turns;
}

test('a wavy line is one line, in both directions, thick and thin, at every zoom (#1342)', async ({
    page,
}) => {
    /* No letter of them goes below its foot. */
    const lines = ['a wave on a leaf', 'كتلة ثالثة'];
    await blank(page);
    await type(page, lines.join('\n'));
    await sizeDocument(page, 14);
    for (const [kind, token] of [
        ['Wavy', 'wave'],
        ['Thick wavy', 'wavyHeavy'],
    ] as const) {
        await keys(page, 'Control+a');
        await font(page, async () => {
            await field(page, 'underline').selectOption({ label: kind });
            await color(page, '#ff0000').click();
        });
        expect(await xmlOf(page)).toContain(`<w:u w:val="${token}" w:color="FF0000"/>`);
        for (const zoom of ['0.75', '1', '1.25', '1.5', '2']) {
            await page.getByRole('combobox', { name: 'Zoom level' }).selectOption(zoom);
            await settle(page);
            for (const [i, text] of lines.entries()) {
                const what = `«${text}» ${kind} at ${zoom}`;
                const columns = await rows(page, await place(page, i, text, text), { red: true });
                expect(unbroken(columns, what), `${what}: it goes up and down`).toBeGreaterThan(8);
            }
        }
        await page.getByRole('combobox', { name: 'Zoom level' }).selectOption('1');
        await settle(page);
    }
});

test('no seam where the colour or the weight changes inside a word', async ({ page }) => {
    const lines = ['oneandonlywave', 'الفتاةالكاتلة'];
    await blank(page);
    await type(page, lines.join('\n'));
    await sizeDocument(page, 16);
    await keys(page, 'Control+a');
    await underline(page, 'Wavy');
    /* A wave of one pixel's height that swings two, at 100 %. */
    const high = 3;
    const of = async (i: number) => rows(page, await place(page, i, lines[i]!, lines[i]!), { high });
    const plain = [await of(0), await of(1)];
    const red = async (i: number, part: string): Promise<void> => {
        await place(page, i, lines[i]!, part);
        await (await ribbonTool(page, 'Home', 'Text colour')).click();
        await page.getByRole('radio', { name: 'Red', exact: true }).click();
        await settle(page);
    };
    await red(0, 'only');
    await red(1, 'ةالك');
    for (const i of [0, 1]) {
        const now = await of(i);
        unbroken(now, lines[i]!);
        expect(now, 'the same wave as in one colour').toEqual(plain[i]);
    }
    /* Bold letters are wider, the wave goes on under them. */
    await place(page, 0, lines[0]!, 'only');
    await keys(page, 'Control+b');
    unbroken(await of(0), 'a bold part');
    await sameAfterReopening(page);
});

test('the Font dialog gives a line its kind and its colour, in one step', async ({ page }) => {
    const text = 'one red line هنا سطر';
    await blank(page);
    await type(page, text);
    await sizeDocument(page, 20);
    await place(page, 0, text, 'red line هنا');
    await oneStep(page, () =>
        font(page, async () => {
            await expect(field(page, 'underline')).toHaveValue('None');
            /* A colour is for a line. */
            await expect(color(page, '#ff0000')).toBeDisabled();
            await field(page, 'underline').selectOption({ label: 'Thick' });
            await color(page, '#ff0000').click();
        }),
    );
    expect(await xmlOf(page)).toContain('<w:u w:val="thick" w:color="FF0000"/>');
    const box = await place(page, 0, text, 'red line');
    unbroken(await rows(page, box, { red: true }), 'the red line');
    /* The dialog shows it, and gives the letters' own colour back. */
    await font(page, async () => {
        await expect(field(page, 'underline')).toHaveValue('Thick');
        await expect(color(page, '#ff0000')).toHaveAttribute('aria-pressed', 'true');
        await automatic(page).click();
    });
    expect(await xmlOf(page)).toContain('<w:u w:val="thick"/>');
    /* Only under the words, and the ribbon's button takes it off again. */
    await place(page, 0, text, 'one red line');
    await underline(page, 'Words only');
    const words = await rows(page, await place(page, 0, text, 'one red line'), { high: 1 });
    const bare = words.filter((column) => column.length === 0).length;
    expect(bare, 'nothing under the two blanks').toBeGreaterThan(8);
    expect(words.length - bare, 'and a line under the words').toBeGreaterThan(3 * bare);
    await sameAfterReopening(page);
    await place(page, 0, text, 'one red line');
    await keys(page, 'Control+u');
    expect(await xmlOf(page)).not.toContain('w:val="words"');
});

test('two lines through the text, or one, or none', async ({ page }) => {
    const text = 'struck out نص مشطوب';
    await blank(page);
    await type(page, text);
    await sizeDocument(page, 26);
    const [one, two] = ['strike', 'double-strike'].map((name) => field(page, name));
    await keys(page, 'Control+a');
    await oneStep(page, () => font(page, () => two!.check()));
    expect(await xmlOf(page)).toContain('<w:dstrike/>');
    /* Between two words nothing but the two lines has ink. */
    const gap = await place(page, 0, text, ' ');
    const [shape] = await ink(page, { ...gap, left: gap.left + 3, right: gap.right - 3 });
    const width = shape!.right - shape!.left;
    const height = shape!.bottom - shape!.top;
    expect(shape!.black, 'two lines and what is between them').toBe((width * height * 2) / 3);

    await keys(page, 'Control+a');
    await font(page, async () => {
        await expect(two!).toBeChecked();
        await one!.check();
        await expect(two!, 'one line or two').not.toBeChecked();
    });
    const xml = await xmlOf(page);
    expect(xml).toContain('<w:strike/>');
    expect(xml).not.toContain('<w:dstrike/>');
    await sameAfterReopening(page);
});

test('a mark stands on every letter, over Arabic too, and the line makes room', async ({ page }) => {
    /* Letters without dots above: what is above them is a mark. */
    const lines = ['some words', 'سطر محمود', 'plain'];
    await blank(page);
    await type(page, lines.join('\n'));
    await sizeDocument(page, 26);
    /* Of a wider line spacing the marks take their room first. */
    await keys(page, 'Control+a');
    await (await ribbonTool(page, 'Home', 'Line spacing')).click();
    await page.getByRole('menuitemradio', { name: /^1\.0/ }).click();
    await settle(page);
    const top = async (i: number) => (await place(page, i, lines[i]!, lines[i]!)).top;
    const before = [await top(0), await top(1), await top(2)];
    for (const [i, text] of lines.slice(0, 2).entries()) {
        await place(page, i, text, text);
        await font(page, () => field(page, 'emphasis').selectOption({ label: 'Dot above' }));
        /* 0.292 of 26 pt, at 96 px to the inch. */
        const grown = (await top(i + 1)) - before[i + 1]! - (i + 1) * 0.292 * 26 * (96 / 72);
        expect(Math.abs(grown), `the line of «${text}» is higher`).toBeLessThan(3);
        const box = await place(page, i, text, text);
        const above = await ink(page, { ...box, bottom: box.top + 8 });
        expect(above.length, `«${text}»: a dot for each letter`).toBe(text.replace(' ', '').length);
        const sizes = above.map((dot) => dot.right - dot.left);
        expect(Math.max(...sizes) - Math.min(...sizes), 'all alike').toBe(0);
    }
    expect(await xmlOf(page)).toContain('<w:em w:val="dot"/>');
    await sameAfterReopening(page);
    /* Typing goes on with them. */
    await place(page, 0, lines[0]!, 's', 6);
    await keys(page, 'ArrowRight');
    await type(page, 'x');
    const longer = `${lines[0]}x`;
    const box = await place(page, 0, longer, longer);
    expect(await ink(page, { ...box, bottom: box.top + 8 })).toHaveLength(10);
});

test('kerning and ligatures are the text’s own', async ({ page }) => {
    const text = 'AVATAR To VA office';
    await blank(page);
    await type(page, text);
    await sizeDocument(page, 26);
    const wide = async (part: string): Promise<number> => {
        const { left, right } = await place(page, 0, text, part);
        return right - left;
    };
    const kerned = await wide('AVATAR');
    await keys(page, 'Control+a');
    const [box, from] = ['kerning', 'kerning-from'].map((name) => field(page, name));
    await oneStep(page, () =>
        font(page, async () => {
            await expect(box!).toBeChecked();
            await box!.uncheck();
            await expect(from!).toBeDisabled();
            await field(page, 'ligatures').selectOption({ label: 'None' });
        }),
    );
    expect(await wide('AVATAR')).toBeGreaterThan(kerned + 4);
    /* From 20 points on: this text has 26. */
    await keys(page, 'Control+a');
    await font(page, async () => {
        await box!.check();
        await from!.fill('20');
    });
    expect(await xmlOf(page)).toContain('<w:kern w:val="40"/>');
    expect(await wide('AVATAR')).toBeCloseTo(kerned, 0);
    await keys(page, 'Control+a');
    await font(page, async () => {
        await expect(from!).toHaveValue('20');
        await expect(field(page, 'ligatures')).toHaveValue('none');
        await from!.fill('40');
    });
    expect(await wide('AVATAR')).toBeGreaterThan(kerned + 4);
    await sameAfterReopening(page);
});

test('a reviewer is told, and Reject gives the text back', async ({ page }) => {
    const text = 'tracked نص متتبع';
    await blank(page);
    await type(page, text);
    const before = await file(page);
    await setTracking(page, true);
    await keys(page, 'Control+a');
    await font(page, async () => {
        await field(page, 'underline').selectOption({ label: 'Double wavy' });
        await color(page, '#ff0000').click();
        await field(page, 'double-strike').check();
        await field(page, 'emphasis').selectOption({ label: 'Dot below' });
    });
    const [card] = await reviewRows(page).allInnerTexts();
    for (const words of ['Underline', 'Double strikethrough', 'Underline colour', 'Emphasis mark']) {
        expect(card).toContain(words);
    }
    await decide(reviewRows(page).first(), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    await setTracking(page, false);
    expect(await file(page)).toEqual(before);
});

test('a style has them too', async ({ page }) => {
    const text = 'a heading in a style';
    await blank(page);
    await type(page, text);
    await (await styleTool(page, 'Normal', 'Edit style…')).click();
    const dialog = page.getByRole('dialog');
    const own = (name: string): Locator => dialog.locator(`[data-nge-field="${name}"]`);
    await own('underline').selectOption({ label: 'Dash, dot' });
    await dialog.getByRole('button', { name: '#38761d' }).last().click();
    await own('emphasis').selectOption({ label: 'Circle above' });
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    const box = await place(page, 0, text, text);
    expect(await ink(page, { ...box, bottom: box.top + 5 })).toHaveLength(16);
    /* Not the text says it, its style does. */
    expect(await xmlOf(page)).not.toContain('w:em ');
    const styles = readZipEntry(await saveFile(page), 'word/styles.xml');
    expect(styles).toContain('<w:u w:val="dotDash" w:color="38761D"/>');
    expect(styles).toContain('<w:em w:val="circle"/>');
    await sameAfterReopening(page);
});

test('a copy takes them along and a paste brings them back', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const text = 'marked نص';
    await blank(page);
    await type(page, text);
    await keys(page, 'Control+a');
    await font(page, async () => {
        await field(page, 'underline').selectOption({ label: 'Dash, dot' });
        await color(page, '#38761d').click();
        await field(page, 'double-strike').check();
        await field(page, 'emphasis').selectOption({ label: 'Comma above' });
    });
    const html = String((await copied(page, () => keys(page, 'Control+c')))['text/html']);
    for (const said of ['dot-dash', '#38761d', 'double', 'text-emphasis']) {
        expect(html).toContain(said);
    }
    /* What the letters have; the paragraph's mark has it too. */
    const ofRuns = async () => (await xmlOf(page)).replace(/<w:pPr>.*?<\/w:pPr>/gs, '');
    const once = await ofRuns();
    await keys(page, 'Control+End', 'Control+v');
    await expect.poll(async () => (await spoken(page))[0]).toContain(text + text);
    const twice = await ofRuns();
    for (const said of [
        '<w:u w:val="dotDash" w:color="38761D"/>',
        '<w:dstrike/>',
        '<w:em w:val="comma"/>',
    ]) {
        const times = (xml: string): number => xml.split(said).length - 1;
        expect(times(once), said).toBeGreaterThan(0);
        /* One run or two: no letter is without it. */
        expect(times(twice), said).toBe((twice.match(/<w:r[ >]/g) ?? []).length);
    }
});
