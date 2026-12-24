import { test, expect, type Page } from '@playwright/test';
import { editorPage, savedXml } from './helpers/clipboard';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { settle } from './helpers/editor';
import { decideAll, setTracking } from './helpers/review';
import { openDocx } from './helpers/tables';

/* Issue #1110 — text typed over whole lines in review mode, once it is
 * accepted, looks as the same keys leave it without review mode: Ctrl+A and a
 * new text over a letter that begins with a heading is no heading. */

const run = (text: string): string =>
    `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const BODY =
    `<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr>${run('Annual report')}</w:p>` +
    `<w:p>${run('Some text here')}</w:p><w:p>${run('The end')}</w:p>` +
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>';
const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/>' +
        '<w:basedOn w:val="Normal"/><w:next w:val="Normal"/></w:style>',
);

/** The style and the text of every line of the document. */
async function lines(page: Page): Promise<string[]> {
    const xml = await savedXml(page);
    return [...xml.matchAll(/<w:p(?: [^>]*)?>([^]*?)<\/w:p>/g)].map(([, inner]) => {
        const style = /<w:pStyle w:val="(\w+)"/.exec(inner!)?.[1] ?? 'Normal';
        const text = [...inner!.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>/g)].map((t) => t[1]);
        return `${style}: ${text.join('')}`;
    });
}

const WHAT: { name: string; keys: (page: Page) => Promise<void>; left: string[] }[] = [
    {
        name: 'a new text over the whole document',
        keys: async (page) => {
            await page.keyboard.press('Control+a');
            await page.keyboard.type('New text');
        },
        left: ['Normal: New text'],
    },
    {
        name: 'Enter over the text of the heading',
        keys: async (page) => {
            await page.keyboard.press('Control+Home');
            await page.keyboard.press('Shift+End');
            await page.keyboard.press('Enter');
            await page.keyboard.type('Below');
        },
        left: ['Heading1: ', 'Normal: Below', 'Normal: Some text here', 'Normal: The end'],
    },
    {
        name: 'Enter over the end of the heading and the start of the next line',
        keys: async (page) => {
            await page.keyboard.press('Control+Home');
            await page.keyboard.press('Control+ArrowRight');
            await page.keyboard.press('Shift+End');
            await page.keyboard.press('Shift+ArrowRight');
            await page.keyboard.press('Control+Shift+ArrowRight');
            await page.keyboard.press('Enter');
        },
        left: ['Heading1: Annual ', 'Heading1: text here', 'Normal: The end'],
    },
];

for (const { name, keys, left } of WHAT) {
    test(`${name} looks the same with and without review mode (#1110)`, async ({ context }) => {
        const page = await editorPage(context);
        const open = async (tracked: boolean): Promise<void> => {
            await openDocx(page, 'letter.docx', storedDocx(documentXml(BODY), STYLES));
            if (tracked) await setTracking(page, true);
            await page.locator('textarea[data-nge-hidden-input]').focus();
            await keys(page);
            await settle(page);
        };
        await open(false);
        expect(await lines(page)).toEqual(left);

        await open(true);
        await decideAll(page, 'Accept');
        expect(await lines(page)).toEqual(left);
        /* One step back, and the other decision: the letter as it was. */
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('Control+z');
        await settle(page);
        await decideAll(page, 'Reject');
        expect(await lines(page)).toEqual([
            'Heading1: Annual report',
            'Normal: Some text here',
            'Normal: The end',
        ]);
    });
}
