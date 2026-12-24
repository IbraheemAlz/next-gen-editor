import { expect, test, type Page } from '@playwright/test';
import {
    book,
    caretAt,
    choose,
    clickPage,
    grid,
    keys,
    lines,
    oneStep,
    pages,
    para,
    picture,
    sameAfterReopening,
    start,
    type,
} from './helpers/combo';
import { settle } from './helpers/editor';
import { clickRect, images, insertPng, RED, waitForImages } from './helpers/images';
import { handle, pull, startCrop, tool } from './helpers/picture-tools';

/* Pictures inside something else: a right-to-left landscape section, the foot
 * of a full page, the header of a long document, a table cell, a zoomed page.
 * Real clicks and keys. */

test.use({ viewport: { width: 1500, height: 1300 } });

const GREEN: [number, number, number] = [32, 176, 64];
/** The pictures of the open story: `x,width x height`, px. */
const boxes = async (page: Page): Promise<string[]> => {
    await settle(page);
    return (await images(page)).map(({ rect: r }) =>
        [r.x, `${Math.round(r.w)}x${Math.round(r.h)}`].join(','),
    );
};

test('a wide picture fills the text of a right-to-left landscape page, and a crop from the left leaves its right side', async ({
    page,
}) => {
    await start(
        page,
        book([
            { body: para('one') },
            { landscape: true, body: para('سطر') + para('', '<w:bidi/>') },
        ]),
    );
    await keys(page, 'Control+End');
    await oneStep(page, async () => {
        await insertPng(page, RED, { width: 2000, height: 500 });
        await waitForImages(page, 1);
    });
    expect(await boxes(page)).toEqual(['96,864x216']);
    await sameAfterReopening(page);
    await keys(page, 'Control+End');
    await clickRect(page, (await images(page))[0]!.rect);
    await oneStep(page, async () => {
        await startCrop(page);
        await pull(page, handle('w'), 100, 0);
        await page.keyboard.press('Enter');
        await settle(page);
    });
    expect(await boxes(page)).toEqual(['196,764x216']);
    await sameAfterReopening(page);
});

test('the same pull makes the same size at 200 %, 50 % and 100 %', async ({ page }) => {
    await start(page, book([{ body: `<w:p>${picture()}</w:p>` + para('Below') }], { picture: GREEN }));
    for (const zoom of [2, 0.5, 1]) {
        await choose(page, 'View', 'Zoom', `${zoom * 100}%`);
        await clickRect(page, (await waitForImages(page, 1))[0]!.rect);
        const after = await oneStep(page, () => pull(page, '.image-handle--se', 48 * zoom, 24 * zoom));
        expect(after.pictures).toHaveLength(1);
        const [{ width_emu, height_emu }] = (await images(page)) as [
            { width_emu: number; height_emu: number },
        ];
        expect([width_emu / 12_700, height_emu / 12_700], `at ${zoom * 100} %`).toEqual([108, 54]);
        await keys(page, 'Control+z');
    }
});

test('a picture at the foot of a full page takes its line along, and a turned one its row', async ({
    page,
}) => {
    await start(
        page,
        book([{ body: lines('line', 50) + para('last') }, { body: grid([['a', '']]) + para('Below') }], {
            picture: GREEN,
        }),
    );
    expect((await pages(page)).map((p) => p.split('|').at(-1))).toEqual(['last', 'Below']);
    for (let i = 0; i < 50; i++) await page.keyboard.press('ArrowDown');
    await keys(page, 'End');
    await oneStep(page, async () => {
        await insertPng(page, RED, { width: 100, height: 60 });
        await waitForImages(page, 1);
    });
    expect((await pages(page)).map((p) => p.split('|').at(-1))).toEqual(['line 50', 'last', 'Below']);
    await keys(page, 'Control+z');
    /* In the second cell of the table on page 2. */
    await clickPage(page, 1, 500, 105);
    await insertPng(page, RED, { width: 100, height: 60 });
    const [put] = await waitForImages(page, 1);
    const below = async (): Promise<number> => {
        await keys(page, 'Control+End');
        return (await caretAt(page))!.y;
    };
    const flat = await below();
    await clickRect(page, put!.rect);
    await oneStep(page, async () => {
        await tool(page, 'Rotate right 90°').click();
        await settle(page);
    });
    expect((await below()) - flat, 'the row is as high as the turned picture').toBeCloseTo(40, 0);
    await sameAfterReopening(page);
});

test('a picture in the header takes its room from every page, and gives it back', async ({ page }) => {
    await start(page, book([{ body: lines('body', 60), headers: { default: 'Head' } }]));
    const tops = async () => (await pages(page)).map((p) => p.split('|')[1]);
    expect(await tops()).toEqual(['body 1', 'body 52']);
    await clickPage(page, 1, 400, 60, { double: true });
    await keys(page, 'End');
    await oneStep(page, async () => {
        await insertPng(page, RED, { width: 200, height: 160 });
        await waitForImages(page, 1);
    });
    expect(await tops()).toEqual(['body 1', 'body 45']);
    await clickRect(page, (await images(page))[0]!.rect);
    await oneStep(page, () => pull(page, '.image-handle--se', -100, -80));
    expect(await tops()).toEqual(['body 1', 'body 50']);
    await type(page, 'x');
    await keys(page, 'Escape');
    expect(await tops()).toEqual(['body 1', 'body 50']);
    await sameAfterReopening(page);
    await clickPage(page, 0, 400, 60, { double: true });
    await clickRect(page, (await waitForImages(page, 1))[0]!.rect);
    await oneStep(page, () => keys(page, 'Delete'));
    expect(await tops()).toEqual(['body 1', 'body 52']);
});
