import { expect, test, type Page } from '@playwright/test';
import {
    book,
    caretAt,
    choose,
    clickPage,
    documentXmlOf,
    keys,
    oneStep,
    pages,
    para,
    sameAfterReopening,
    start,
    type,
} from './helpers/combo-pages';
import { ribbonTool, settle } from './helpers/editor';

/* Page setup while a header or footer is edited (#1113): it is for the section
 * whose page the header is on, and the header stays open, as in Word. A
 * document's first header, made on a page of a later section, is the header of
 * the pages in front too (#1220). Real clicks and keys. */

test.use({ viewport: { width: 1500, height: 1300 } });

const PAGE_2 = '<w:pageBreakBefore/>';
const band = (page: Page) => page.locator('.story-band');
const enter = (page: Page, n: number, area: 'header' | 'footer' = 'header') =>
    clickPage(page, n, 400, area === 'header' ? 60 : 1000, { double: true });

/** Every section of the saved file: its paper and margins, how many columns,
 *  and which headers and footers it names. */
const sections = async (page: Page): Promise<string[]> =>
    [...(await documentXmlOf(page)).matchAll(/<w:sectPr\b.*?<\/w:sectPr>/gs)].map(([xml]) => {
        const said = (tag: string, name: string) =>
            new RegExp(`<w:${tag}\\b[^>]*\\bw:${name}="([^"]*)"`).exec(xml)?.[1];
        const paper = `${said('pgSz', 'w')} x ${said('pgSz', 'h')}, ${said('pgMar', 'left')}`;
        const columns = said('cols', 'num') ? `, ${said('cols', 'num')} columns` : '';
        const bands = [...xml.matchAll(/<w:(header|footer)Reference w:type="(\w+)"/g)];
        return `${paper}${columns}${bands.map(([, area, kind]) => `, ${kind} ${area}`).join('')}`;
    });

test('margins, paper and columns from an open header are for its section (#1113)', async ({
    page,
}) => {
    const mine = { headers: { default: 'Head' } };
    await start(
        page,
        book([
            { body: para('one'), headers: { default: 'First' } },
            { body: para('two') + para('three', PAGE_2), ...mine },
            { body: para('four') },
        ]),
    );
    const PLAIN = '12240 x 15840, 1440';
    const first = `${PLAIN}, default header`;
    expect(await sections(page)).toEqual([first, first, PLAIN]);

    await enter(page, 2);
    await keys(page, 'End');
    const setups: Array<[string, string | RegExp, string]> = [
        ['Margins', /^Narrow/, '12240 x 15840, 720, default header'],
        ['Orientation', 'Landscape', '15840 x 12240, 720, default header'],
        ['Columns', /^Two/, '15840 x 12240, 720, 2 columns, default header'],
    ];
    for (const [button, item, second] of setups) {
        await oneStep(page, () => choose(page, 'Layout', button, item), button);
        expect(await sections(page), button).toEqual([first, second, PLAIN]);
        await expect(band(page), `${button}: the header is still open`).toHaveCount(1);
    }
    /* The keys are still in the header, on its page. */
    expect((await caretAt(page))!.page).toBe(2);
    await type(page, '!');
    expect(await pages(page)).toEqual(['First|one', 'Head!|two', 'Head!|three', 'Head!|four']);
    await keys(page, 'Escape');
    await expect(band(page)).toHaveCount(0);
    await sameAfterReopening(page);
});

test('the page setup box opened from a footer is about its section (#1113)', async ({ page }) => {
    await start(
        page,
        book([
            { body: para('one'), footers: { default: 'Foot' } },
            { landscape: true, body: para('two') },
        ]),
    );
    await clickPage(page, 1, 400, 780, { double: true });
    await expect(band(page)).toHaveCount(1);
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    const box = page.getByRole('dialog', { name: 'Page Setup' });
    /* It says what that section has. */
    await expect(box.getByRole('radio', { name: 'Landscape' })).toBeChecked();
    await box.getByLabel('Left', { exact: true }).fill('2');
    await oneStep(page, () => box.getByRole('button', { name: 'Apply' }).click(), 'the box');
    const [one, two] = await sections(page);
    expect(one).toBe('12240 x 15840, 1440, default footer');
    expect(two).toMatch(/^15840 x 12240, (?!1440)/);
    await expect(band(page)).toHaveCount(1);
    await type(page, 'My ');
    expect(await pages(page)).toEqual(['one|My Foot', 'two|My Foot']);
});

test('the first header, typed on a page of section 2, is on every page (#1220)', async ({
    page,
}) => {
    await start(
        page,
        book([{ body: para('one') }, { body: para('two') }, { body: para('three') }]),
    );
    await enter(page, 1);
    await type(page, 'Head');
    expect((await caretAt(page))!.page, 'the caret stays where one clicked').toBe(1);
    await keys(page, 'Escape');
    await enter(page, 2, 'footer');
    await type(page, 'Foot');
    await keys(page, 'Escape');
    expect(await pages(page)).toEqual(['Head|one|Foot', 'Head|two|Foot', 'Head|three|Foot']);
    const PLAIN = '12240 x 15840, 1440';
    expect(await sections(page)).toEqual([
        `${PLAIN}, default header, default footer`,
        PLAIN,
        PLAIN,
    ]);
    await sameAfterReopening(page);

    /* Section 3 cut loose has its own from then on. */
    await enter(page, 2);
    await (await ribbonTool(page, 'Header & Footer', 'Link to previous section')).click();
    await settle(page);
    await keys(page, 'End');
    await type(page, ' 3');
    expect(await pages(page)).toEqual(['Head|one|Foot', 'Head|two|Foot', 'Head 3|three|Foot']);
});
