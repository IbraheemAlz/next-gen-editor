import { test, expect, type Page } from '@playwright/test';
import { copied, firePaste } from './helpers/clipboard';
import {
    arabic,
    everyWay,
    heading,
    item,
    keys,
    link,
    openBody,
    para,
    reopens,
    run,
    said,
    table,
    thereAndBack,
    type Act,
} from './helpers/combo';
import { boot } from './helpers/editor';
import { replyTo } from './helpers/replies';

/* Every test opens its document several times and saves it after each step. */
test.describe.configure({ timeout: 300_000 });

/* Cut, copied and pasted with what stands around it: a whole document taken
 * out and put back, an item moved with the items under it, a piece of a web page
 * and lines of plain text dropped into a list, a heading, a right-to-left line
 * and a cell. */

test.beforeEach(async ({ context, page }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await boot(page);
});

const cut = async (page: Page): Promise<void> => {
    await copied(page, () => page.keyboard.press('Control+x'));
};
const paste = async (page: Page): Promise<void> => {
    await replyTo(page, ['PASTE_HTML', 'PASTE_PLAIN'], () => page.keyboard.press('Control+v'));
};

test('everything cut and pasted back is the same document', async ({ page }) => {
    const body =
        heading('Annual report') +
        para(run('See ') + link('the figures') + run(' and ') + run('mind', '<w:b/><w:bCs/>') + run(' them.')) +
        item('Buy') +
        item('bread', 1) +
        item('Sell') +
        item('a point', 0, 1) +
        arabic('النتائج جيدة جدا') +
        table(para('in the cell') + arabic('في الخلية')) +
        para('The last line.', '<w:jc w:val="center"/>');
    await openBody(page, body);
    const before = await said(page);
    const after = await thereAndBack(page, [
        {
            what: 'cutting everything',
            do: async () => {
                await page.keyboard.press('Control+a');
                await cut(page);
            },
        },
        { what: 'pasting it back', do: paste },
    ]);
    expect(after).toEqual(before);
    await reopens(page);
});

test('an item moves with the items under it, and the list counts on', async ({ page }) => {
    const open = (p: Page): Promise<void> =>
        openBody(p, item('one') + item('two') + item('two a', 1) + item('two b', 1) + item('three'));
    const after = await everyWay(page, open, [
        {
            what: 'cutting the second item with its two',
            do: async () => {
                await keys('ArrowDown', 'Home', 'Shift+ArrowDown', 'Shift+ArrowDown', 'Shift+ArrowDown')(page);
                await cut(page);
            },
        },
        {
            what: 'pasting it in front of the first',
            do: async () => {
                await page.keyboard.press('Control+Home');
                await paste(page);
            },
        },
    ]);
    expect(after.document).toEqual([
        'P(pStyle=ListParagraph numPr(ilvl=0 numId=2)): "two"',
        'P(pStyle=ListParagraph numPr(ilvl=1 numId=2)): "two a"',
        'P(pStyle=ListParagraph numPr(ilvl=1 numId=2)): "two b"',
        'P(pStyle=ListParagraph numPr(ilvl=0 numId=2)): "one"',
        'P(pStyle=ListParagraph numPr(ilvl=0 numId=2)): "three"',
    ]);
});

/** A piece of a web page, inside one of its paragraphs. */
const WEB = {
    'text/html': '<span>one <a href="https://example.com/a">link</a> and <b>more</b> </span>',
    'text/plain': 'one link and more ',
};
const LINES = { 'text/plain': 'one\ntwo ' };

const ITEM = 'P(pStyle=ListParagraph numPr(ilvl=0 numId=2))';
const RTL = 'P(bidi rPr(rtl))';
const LINK = '"one "[hyperlink:https://example.com/a <rStyle=Hyperlink>"link"]" and "<b bCs>"more';
const INTO: Array<{ what: string; body: string; web: string[]; lines: string[] }> = [
    {
        what: 'a heading',
        body: heading('The title'),
        web: [`P(pStyle=Heading1): "The ${LINK.slice(1)} "<>"title"`],
        lines: ['P(pStyle=Heading1): "The one"', 'P(pStyle=Heading1): "two title"'],
    },
    {
        what: 'an item',
        body: item('The item'),
        web: [`${ITEM}: "The ${LINK.slice(1)} "<>"item"`],
        lines: [`${ITEM}: "The one"`, `${ITEM}: "two item"`],
    },
    {
        what: 'a right-to-left line',
        body: arabic('النتائج جيدة'),
        web: [`${RTL}: <rtl>"النتائج "<>${LINK}"<b bCs rtl>" "<rtl>"جيدة"`],
        lines: [`${RTL}: <rtl>"النتائج "<>"one"`, `${RTL}: "two"<rtl>" جيدة"`],
    },
    {
        what: 'a cell',
        body: table(para('The cell')),
        web: ['ROW', '  CELL', `    P: "The ${LINK.slice(1)} "<>"cell"`, '  CELL', '    P: "beside"'],
        lines: ['ROW', '  CELL', '    P: "The one"', '    P: "two cell"', '  CELL', '    P: "beside"'],
    },
];

for (const { what, body, web, lines } of INTO) {
    test(`a piece of a web page and plain lines pasted into the middle of ${what}`, async ({ page }) => {
        /** Behind the first word. */
        const into = (flavours: Record<string, string>): Act => ({
            what: 'the paste',
            do: async () => {
                await page.keyboard.press(body === INTO[2]!.body ? 'Control+ArrowLeft' : 'Control+ArrowRight');
                await firePaste(page, flavours);
            },
        });
        const open = (p: Page): Promise<void> => openBody(p, body + para('after'));
        const pasted = await everyWay(page, open, [into(WEB)]);
        expect(pasted.document!.slice(0, -1)).toEqual(web);
        const plain = await everyWay(page, open, [into(LINES)]);
        expect(plain.document!.slice(0, -1)).toEqual(lines);
    });
}
