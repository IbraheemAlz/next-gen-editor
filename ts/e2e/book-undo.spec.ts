import { test, expect, type Page } from '@playwright/test';
import { picture, withPictures } from './helpers/arabic';
import { goBehind } from './helpers/book-page';
import {
    book,
    clickPage,
    grid,
    heading,
    keys,
    note,
    para,
    parts,
    picture as pictureMark,
    start,
    type,
} from './helpers/combo-pages';
import { ribbonTool, settle, type RibbonTab } from './helpers/editor';
import { images } from './helpers/images';
import { wrapText } from './helpers/picture-tools';
import { toldSelection, watchSelection } from './helpers/selection';
import { pickTableSize } from './helpers/tables';

/* Issues #643 / #673 / #1230 - Undo and Redo as somebody uses them who has
 * worked for an hour: sixty different things one after the other in one
 * document with a table, lists, a picture, footnotes, a header and Arabic text,
 * done with the mouse, the keys and the ribbon. Then Ctrl+Z all the way back,
 * Ctrl+Y all the way on, and halfway back again to go on from there.
 *
 * At every stop: the file is the one of that moment, the pages on the screen are
 * painted as they were, the caret (or the selection) is where Word leaves it -
 * back at the place the step was made from, on behind what came again - and that
 * place is in view. Each thing is ONE step, unless it says otherwise.
 *
 * The order is a shuffle with a fixed seed: `SEED=7` tries another one. It takes
 * some minutes, so it is not part of the suite:
 * `PW_BOOK=1 pnpm exec playwright test book-undo`. */

const SEED = Number(process.env.SEED ?? 1230);
const INPUT = 'textarea[data-nge-hidden-input]';

/** mulberry32: the same order on every machine. */
function shuffled<T>(of: readonly T[], seed: number): T[] {
    let a = seed;
    const below = (n: number): number => {
        a = (a + 0x6d2b79f5) | 0;
        let t = Math.imul(a ^ (a >>> 15), 1 | a);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return Math.floor((((t ^ (t >>> 14)) >>> 0) / 4294967296) * n);
    };
    const out = [...of];
    for (let i = out.length - 1; i > 0; i--) {
        const j = below(i + 1);
        [out[i], out[j]] = [out[j]!, out[i]!];
    }
    return out;
}

/* ---- the document --------------------------------------------------------- */

const LATIN = (
    'amber birch cedar daisy ebony fjord grape hazel ivory jewel karma lemon mango nylon olive pearl quartz ' +
    'raven sable tulip umbra velvet willow xenon yucca zebra acorn basil coral delta ember flint gecko heron ' +
    'indigo jasper kelp lilac maple nectar onyx poppy'
).split(' ');
const ARABIC = ['كتاب', 'قلم', 'شجرة', 'مدينة', 'بحر', 'قمر', 'وردة', 'جبل'];

const DOCUMENT = book(
    [
        {
            body: [
                heading('An hour of work'),
                ...LATIN.slice(0, 14).map((w) => para(`Here stands ${w} in its own line of words`)),
                para('First item apple'),
                para('Second item pear'),
                para('Third item plum'),
                ...ARABIC.slice(0, 4).map((w) => para(`هنا تقف ${w} في سطرها`)),
                grid([
                    ['north', 'south', 'east'],
                    ['spring', 'summer', 'autumn'],
                    ['iron', 'copper', 'silver'],
                ]),
                ...LATIN.slice(14, 28).map((w) => para(`Here stands ${w} in its own line of words`)),
                `<w:p><w:r><w:t xml:space="preserve">A picture </w:t></w:r>${pictureMark()}<w:r><w:t xml:space="preserve"> beside harbour words</w:t></w:r></w:p>`,
                `<w:p><w:r><w:t xml:space="preserve">Somebody said island</w:t></w:r>${note(1)}<w:r><w:t xml:space="preserve"> and more</w:t></w:r></w:p>`,
                ...ARABIC.slice(4).map((w) => para(`هنا تقف ${w} في سطرها`)),
                ...LATIN.slice(28).map((w) => para(`Here stands ${w} in its own line of words`)),
                para('The end'),
            ].join(''),
            headers: { default: 'Top of the page' },
        },
    ],
    { footnotes: ['the lighthouse note'], picture: [32, 176, 64] },
);

/* ---- hands ---------------------------------------------------------------- */

/** The caret behind `word`, which stands in the document once: a real click. */
async function behind(page: Page, word: string): Promise<void> {
    await goBehind(page, word);
    const caret = page.locator('.editor-page .caret');
    const box = (await caret.boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    await settle(page);
}

/** `word` selected by a double click on its last letter. */
async function on(page: Page, word: string): Promise<void> {
    await goBehind(page, word);
    const box = (await page.locator('.editor-page .caret').boundingBox())!;
    const inside = /[\u0600-\u06FF]/.test(word) ? 3 : -3;
    await page.mouse.dblclick(box.x + box.width / 2 + inside, box.y + box.height / 2);
    await settle(page);
}

const press = async (page: Page, tab: RibbonTab, name: string | RegExp): Promise<void> => {
    await (await ribbonTool(page, tab, name)).click();
    await settle(page);
};

/** A letter from a dead key: `´`, then `é`. */
async function accent(page: Page, dead: string, letter: string): Promise<void> {
    const cdp = await page.context().newCDPSession(page);
    const shown = { text: dead, selectionStart: 1, selectionEnd: 1 };
    await cdp.send('Input.imeSetComposition', shown);
    await cdp.send('Input.insertText', { text: letter });
    await cdp.detach();
}

/** The one picture in the text, selected by a click. */
async function clickPicture(page: Page): Promise<void> {
    await goBehind(page, 'A picture');
    const [img] = await images(page);
    const card = page.locator('.editor-page').filter({ has: page.locator('.caret') });
    const caret = (await card.locator('.caret').boundingBox())!;
    await page.mouse.click(caret.x + 20, caret.y + caret.height - 8);
    await settle(page);
    expect(img, 'the picture is there').toBeTruthy();
    await expect(page.locator('.image-handles')).toBeVisible();
}

/* ---- sixty things --------------------------------------------------------- */

interface Act {
    what: string;
    /** To the place, and what is selected there. */
    aim: (page: Page) => Promise<unknown>;
    act: (page: Page) => Promise<unknown>;
    /** How often Ctrl+Z has to be pressed for it (default: once). */
    steps?: number;
}

const at = (word: string, ...then: string[]) => async (page: Page): Promise<void> => {
    await behind(page, word);
    if (then.length > 0) await keys(page, ...then);
};
const word = (w: string) => (page: Page) => on(page, w);
const hit = (...names: string[]) => (page: Page) => keys(page, ...names);
const write = (text: string) => (page: Page) => type(page, text);
const tool = (tab: RibbonTab, name: string | RegExp) => (page: Page) => press(page, tab, name);
const pick = (tab: RibbonTab, name: string, item: RegExp) => async (page: Page): Promise<void> => {
    await press(page, tab, name);
    await page
        .getByRole('menu')
        .last()
        .locator('[role^="menuitem"]')
        .filter({ hasText: item })
        .first()
        .click();
    await settle(page);
};
const header = async (page: Page): Promise<void> => {
    await keys(page, 'Control+Home');
    /* The top of the page may be out of view, and the ruler over it. */
    await page.locator('.editor-page').first().evaluate((el) => el.scrollIntoView());
    await clickPage(page, 0, 300, 60, { double: true });
    await expect(page.getByRole('tab', { name: 'Header & Footer', exact: true })).toBeVisible();
    await keys(page, 'End');
};

const ACTS: Act[] = [
    /* Text. */
    { what: 'words are typed', aim: at('amber'), act: write(' and more of it') },
    { what: 'a word is typed over', aim: word('birch'), act: write('oak') },
    { what: 'Backspace three times', aim: at('cedar'), act: hit('Backspace', 'Backspace', 'Backspace') },
    { what: 'Delete twice', aim: at('daisy'), act: hit('Delete', 'Delete') },
    { what: 'Ctrl+Backspace', aim: at('ebony'), act: hit('Control+Backspace') },
    { what: 'Ctrl+Delete', aim: at('fjord'), act: hit('Control+Delete') },
    { what: 'Enter in a line', aim: at('grape'), act: hit('Enter') },
    { what: 'a line break', aim: at('hazel'), act: hit('Shift+Enter') },
    { what: 'Backspace joins two lines', aim: at('ivory', 'Home'), act: hit('Backspace') },
    { what: 'Delete joins two lines', aim: at('jewel', 'End'), act: hit('Delete') },
    { what: 'a tab', aim: at('karma'), act: hit('Tab') },
    {
        what: 'letters from dead keys',
        aim: at('lemon'),
        act: async (page) => {
            await page.keyboard.type(' caf');
            await accent(page, '´', 'é');
            await page.keyboard.type(' ma');
            await accent(page, '~', 'ñ');
            await page.keyboard.type('ana');
            await settle(page);
        },
    },
    { what: 'a word is deleted', aim: word('mango'), act: hit('Delete') },
    { what: 'two lines are typed over', aim: at('nylon', 'Shift+ArrowDown'), act: write('gone') },
    { what: 'a word is cut', aim: word('olive'), act: hit('Control+x') },
    {
        what: 'a word is pasted',
        aim: async (page) => {
            await on(page, 'pearl');
            await keys(page, 'Control+c');
            await behind(page, 'quartz');
        },
        act: hit('Control+v'),
    },

    /* Its look. */
    { what: 'bold', aim: word('raven'), act: hit('Control+b') },
    { what: 'italic', aim: word('sable'), act: hit('Control+i') },
    { what: 'underlined', aim: word('tulip'), act: hit('Control+u') },
    { what: 'struck through', aim: word('umbra'), act: tool('Home', 'Strikethrough') },
    { what: 'raised', aim: word('velvet'), act: tool('Home', 'Superscript') },
    { what: 'larger', aim: word('willow'), act: tool('Home', 'Grow font') },
    { what: 'highlighted', aim: word('xenon'), act: async (page) => {
        await press(page, 'Home', 'Highlight colour');
        await page.getByRole('gridcell', { name: '#ffff00' }).click();
    } },
    { what: 'coloured', aim: word('yucca'), act: async (page) => {
        await press(page, 'Home', 'Text colour');
        await page.getByRole('radio', { name: 'Red', exact: true }).click();
    } },
    { what: 'one word in bold while typing', aim: at('zebra', 'Control+b'), act: write(' strong') },

    /* Paragraphs. */
    { what: 'centred', aim: at('acorn'), act: hit('Control+e') },
    { what: 'to the right', aim: at('basil'), act: hit('Control+r') },
    { what: 'justified', aim: at('coral'), act: hit('Control+j') },
    { what: 'a heading', aim: at('delta'), act: hit('Control+Alt+2') },
    { what: 'indented', aim: at('ember'), act: tool('Home', 'Increase indent') },
    { what: 'from right to left', aim: at('flint'), act: tool('Home', 'Right to left') },
    { what: 'further apart', aim: at('gecko'), act: pick('Home', 'Line spacing', /^2/) },

    /* Lists: three lines are one from the start. */
    { what: 'a new list', aim: at('heron'), act: tool('Home', 'Bulleted list') },
    { what: 'Enter in a list', aim: at('apple'), act: hit('Enter') },
    { what: 'an item one level down', aim: at('pear', 'Home'), act: hit('Tab') },
    { what: 'Backspace takes the number', aim: at('plum', 'Home'), act: hit('Backspace') },

    /* Arabic. */
    { what: 'Arabic words are typed', aim: at('كتاب'), act: write(' جديد وجميل') },
    { what: 'an Arabic word is typed over', aim: word('قلم'), act: write('ورق') },
    { what: 'a number in an Arabic line', aim: at('شجرة'), act: write(' 2026') },
    { what: 'an English word in an Arabic line', aim: at('مدينة'), act: write(' Riyadh') },
    { what: 'Backspace in an Arabic word', aim: at('بحر'), act: hit('Backspace', 'Backspace') },
    { what: 'an Arabic word in bold', aim: word('قمر'), act: hit('Control+b') },
    { what: 'Enter in an Arabic line', aim: at('وردة'), act: hit('Enter') },
    { what: 'an Arabic line from the left', aim: at('جبل'), act: tool('Home', 'Left to right') },

    /* The table. */
    { what: 'typing in a cell', aim: at('north'), act: write(' pole') },
    { what: 'Enter in a cell', aim: at('south'), act: hit('Enter') },
    { what: 'a cell in the middle', aim: at('summer'), act: hit('Control+e') },
    { what: 'a row below', aim: at('spring'), act: tool('Table', 'Insert row below') },
    { what: 'Tab behind the last cell', aim: at('silver'), act: hit('Tab') },

    /* The picture and the notes. */
    { what: 'the text goes round a picture', aim: clickPicture, act: (page) => wrapText(page, 'Square') },
    { what: 'a footnote and its text', aim: at('indigo'), act: async (page) => {
        await press(page, 'References', 'Insert footnote');
        await type(page, 'a new note');
    }, steps: 2 },
    { what: 'typing in an old footnote', aim: at('lighthouse'), act: write(' keeper') },

    /* The header. */
    { what: 'typing in the header', aim: header, act: write(' of this book') },

    /* Things put in. */
    { what: 'a page break', aim: at('jasper'), act: hit('Control+Enter') },
    { what: 'a table', aim: at('kelp'), act: (page) => pickTableSize(page) },
    { what: 'a text box and its text', aim: at('lilac'), act: async (page) => {
        await press(page, 'Insert', 'Insert text box');
        await type(page, 'in the box');
    }, steps: 2 },
    { what: 'a horizontal line', aim: at('maple'), act: tool('Insert', 'Horizontal line') },
    { what: 'a symbol', aim: at('nectar'), act: async (page) => {
        await press(page, 'Insert', 'Insert symbol');
        await page.locator('.nge-symbols__box [aria-label="Em dash"]').click();
        await page.keyboard.press('Escape');
    } },
    { what: 'an address becomes a link', aim: at('onyx'), act: write(' see www.example.com for it'), steps: 3 },

    /* The document. */
    { what: 'narrow margins', aim: at('poppy'), act: pick('Layout', 'Margins', /^Narrow/) },
];

/* ---- what there is to see -------------------------------------------------- */

interface Selection {
    range: unknown;
    caret: { x: number; y: number; h: number };
    editing_story?: { area: string; rid: string };
    selection_kind?: unknown;
    undo_depth: number;
    can_undo: boolean;
    can_redo: boolean;
}

/** Where the caret is or what is selected, in which story. */
const place = ({ range, editing_story: story, selection_kind }: Selection): unknown => ({
    range,
    story: story && `${story.area} ${story.rid}`,
    kind: selection_kind,
});

/** The painted pages, by their number: those that have a canvas now. */
async function painted(page: Page): Promise<Map<number, string>> {
    const out = new Map<number, string>();
    const shown = await page
        .locator('.editor-page')
        .evaluateAll((cards) => cards.map((c) => Number((c as HTMLElement).dataset.pageIndex)));
    for (const idx of shown) {
        const png = await picture(page, idx);
        if (png) out.set(idx, png.toString('base64'));
    }
    return out;
}

/** The caret or what is selected is on the screen. */
const inView = (page: Page): Promise<boolean> =>
    page.evaluate(() => {
        const view = document.querySelector('.editor-viewport')!.getBoundingClientRect();
        const marks = '.editor-page .caret, .editor-page .selection-rect, .image-handles';
        return [...document.querySelectorAll(marks)].some((mark) => {
            const r = mark.getBoundingClientRect();
            return r.bottom > view.top && r.top < view.bottom && r.right > view.left && r.left < view.right;
        });
    });

interface Stop {
    file: Record<string, string>;
    pages: Map<number, string>;
}

const stop = async (page: Page): Promise<Stop> => ({
    file: await parts(page),
    pages: await painted(page),
});

/** What differs, short enough to be read. */
function difference(now: Stop, then: Stop): string | undefined {
    for (const name of new Set([...Object.keys(now.file), ...Object.keys(then.file)])) {
        const [a, b] = [now.file[name] ?? '', then.file[name] ?? ''];
        if (a === b) continue;
        let i = 0;
        while (a[i] === b[i]) i++;
        const cut = (s: string): string => s.slice(Math.max(0, i - 120), i + 160);
        return `${name}: …${cut(a)}… instead of …${cut(b)}…`;
    }
    for (const [idx, png] of now.pages) {
        const was = then.pages.get(idx);
        if (was !== undefined && was !== png) return `page ${idx + 1} is painted differently`;
    }
    return undefined;
}

/* ---- the test --------------------------------------------------------------- */

test.use({
    viewport: { width: 1280, height: 900 },
    permissions: ['clipboard-read', 'clipboard-write'],
});

test('sixty things, all the way back and all the way on', async ({ page }) => {
    test.setTimeout(2_400_000);
    expect(ACTS.length).toBeGreaterThanOrEqual(60);
    await withPictures(page);
    await start(page, DOCUMENT);
    page.setDefaultTimeout(60_000);
    /* The list is there before the hour begins. */
    await goBehind(page, 'First item');
    await keys(page, 'Home', 'Shift+ArrowDown', 'Shift+ArrowDown', 'Shift+End');
    await press(page, 'Home', 'Numbered list');
    await watchSelection(page);

    const acts = shuffled(ACTS, SEED);
    const wrong: string[] = [];
    const stops: Stop[] = [];
    const from: unknown[] = [];
    const to: unknown[] = [];
    const steps: number[] = [];
    let depth = 0;
    for (const [i, act] of acts.entries()) {
        await keys(page, 'Escape');
        await act.aim(page);
        await settle(page);
        const before = await toldSelection<Selection>(page);
        if (i === 0) stops.push(await stop(page));
        else if (before.undo_depth !== depth) wrong.push(`${i} ${act.what}: the way there is a step`);
        from.push(place(before));
        let after = before;
        try {
            await act.act(page);
            await settle(page);
            after = await toldSelection<Selection>(page);
        } catch (e) {
            wrong.push(`${i} ${act.what}: ${String(e).slice(0, 300)}`);
            await keys(page, 'Escape');
        }
        depth = after.undo_depth;
        to.push(place(after));
        steps.push(after.undo_depth - before.undo_depth);
        stops.push(await stop(page));
        if (steps[i] !== (act.steps ?? 1)) {
            wrong.push(`${i} ${act.what}: ${steps[i]} steps instead of ${act.steps ?? 1}`);
        }
        if (difference(stops[i + 1]!, stops[i]!) === undefined) {
            wrong.push(`${i} ${act.what}: nothing changed`);
        }
        if (process.env.UNDO_SAYS) console.log(`${i} ${act.what} ${steps[i]} ${wrong.length}`);
    }
    if (process.env.UNDO_SAYS) console.log(wrong.join('\n'));

    const look = async (key: string, i: number, n: number, then: Stop, where: unknown) => {
        for (let k = 0; k < n; k++) await page.keyboard.press(key);
        await settle(page);
        const what = `${key}, ${i} ${acts[i]!.what}`;
        const now = await toldSelection<Selection>(page);
        const other = difference(await stop(page), then);
        if (other) wrong.push(`${what}: ${other}`);
        if (JSON.stringify(place(now)) !== JSON.stringify(where)) {
            wrong.push(`${what}: at ${JSON.stringify(place(now))} instead of ${JSON.stringify(where)}`);
        }
        if (!(await inView(page))) wrong.push(`${what}: out of view`);
        if (process.env.UNDO_SAYS) console.log(what, wrong.length);
        return now;
    };
    await page.locator(INPUT).focus();
    for (let i = acts.length - 1; i >= 0; i--) {
        await look('ControlOrMeta+z', i, steps[i]!, stops[i]!, from[i]);
    }
    for (let i = 0; i < acts.length; i++) {
        const now = await look('ControlOrMeta+y', i, steps[i]!, stops[i + 1]!, to[i]);
        if (i === acts.length - 1) expect(now.can_redo, 'that was all').toBe(false);
    }
    expect(wrong.join('\n')).toBe('');

    /* Halfway back, and on from there: what was undone is gone for good. */
    const half = Math.floor(acts.length / 2);
    for (let i = acts.length - 1; i >= half; i--) {
        for (let k = 0; k < steps[i]!; k++) await page.keyboard.press('ControlOrMeta+z');
    }
    await keys(page, 'Escape');
    await behind(page, 'The end');
    await type(page, ' of it');
    const written = await stop(page);
    await keys(page, 'ControlOrMeta+y');
    expect(difference(await stop(page), written), 'nothing to do again').toBeUndefined();
    await keys(page, 'ControlOrMeta+z');
    expect(difference(await stop(page), stops[half]!), 'and one step back').toBeUndefined();
});
