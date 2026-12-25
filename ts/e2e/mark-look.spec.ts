/* Issue #372 - text typed in an empty line looks like the line's paragraph mark
 * in everything Word gives to it, and so does the line Enter makes behind it:
 * also what the file says and this editor has no button for (the language, the
 * kerning, a character style). Real keys, the saved file, the language list. */
import { expect, test, type Page } from '@playwright/test';
import { openBody, para, run } from './helpers/combo';
import { type } from './helpers/arabic';
import { boot, ribbonTool, settle } from './helpers/editor';
import { savedXml } from './helpers/outline';
import { decideAll, openThroughFileMenu, saveThroughFileMenu, setTracking } from './helpers/review';

test.describe.configure({ timeout: 120_000 });

const INPUT = 'textarea[data-nge-hidden-input]';

interface Look {
    name: string;
    rpr: string;
    /** What is left of it without its formatting. */
    plain: string;
    language: string;
    words: [string, string];
}
const LOOKS: Look[] = [
    {
        name: 'French',
        rpr: '<w:rStyle w:val="Strong"/><w:b/><w:color w:val="C00000"/><w:kern w:val="28"/><w:sz w:val="32"/><w:lang w:val="fr-FR"/>',
        plain: '<w:lang w:val="fr-FR"/>',
        language: 'French',
        words: ['Bonjour', 'tout le monde'],
    },
    {
        name: 'Arabic',
        rpr: '<w:noProof/><w:color w:val="0070C0"/><w:szCs w:val="32"/><w:rtl/><w:lang w:bidi="ar-EG"/>',
        plain: '<w:noProof/><w:rtl/><w:lang w:bidi="ar-EG"/>',
        language: 'Arabic (Egypt)',
        words: ['مرحبا', 'أهلا وسهلا'],
    },
];

const line = (rpr: string, text = ''): string =>
    para(text && run(text, rpr), `${rpr.includes('<w:rtl/>') ? '<w:bidi/>' : ''}<w:rPr>${rpr}</w:rPr>`);
const inCell = (content: string): string =>
    '<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="6000"/></w:tblGrid>' +
    `<w:tr><w:tc><w:tcPr><w:tcW w:w="6000" w:type="dxa"/></w:tcPr>${content}</w:tc></w:tr></w:tbl>`;

/** The document `middle` stands in, the caret in its empty line. */
async function openAt(page: Page, middle: string): Promise<void> {
    await boot(page);
    await openBody(page, para('before') + middle + para('after'));
    await page.keyboard.press('ArrowDown');
    await settle(page);
}

const press = async (page: Page, key: string): Promise<void> => {
    await page.locator(INPUT).focus();
    await page.keyboard.press(key);
    await settle(page);
};

/** What the language list of the status bar says. */
const language = (page: Page): Promise<string> =>
    page
        .getByRole('combobox', { name: 'Language' })
        .evaluate((el: HTMLSelectElement) => el.selectedOptions[0]?.label ?? '');

for (const { name, rpr, plain, language: tongue, words } of LOOKS) {
    const [one, two] = words;

    test(`${name}: the typed text and the next line have the whole look`, async ({ page }) => {
        await openAt(page, line(rpr));
        const before = await savedXml(page);
        await type(page, one);
        await press(page, 'Enter');
        await type(page, two);
        const xml = await savedXml(page);
        expect(xml).toContain(line(rpr, one) + line(rpr, two));
        await expect.poll(() => language(page)).toBe(tongue);

        /* The same after File > Save and File > Open. */
        await openThroughFileMenu(page, await saveThroughFileMenu(page));
        expect(await savedXml(page)).toBe(xml);

        /* In a table cell; and every step is taken back. */
        await openBody(page, para('before') + inCell(line(rpr)) + para('after'));
        await page.keyboard.press('ArrowDown');
        await type(page, one);
        await press(page, 'Enter');
        await type(page, two);
        expect(await savedXml(page)).toContain(inCell(line(rpr, one) + line(rpr, two)));
        await expect(async () => {
            await press(page, 'Control+z');
            expect(await savedXml(page)).toBe(before.replace(line(rpr), inCell(line(rpr))));
        }).toPass();
    });

    test(`${name}: Clear All Formatting leaves the line its language`, async ({ page }) => {
        await openAt(page, line(rpr));
        await (await ribbonTool(page, 'Home', 'Clear all formatting')).click();
        await settle(page);
        await type(page, one);
        const [ppr] = line(plain).match(/<w:rPr>.*<\/w:rPr>/)!;
        const xml = await savedXml(page);
        expect(xml).toContain(`${ppr}</w:pPr>${run(one, plain)}</w:p>`);
        await expect.poll(() => language(page)).toBe(tongue);
    });

    test(`${name}: with changes tracked, all of it is rejected or kept`, async ({ page }) => {
        await openAt(page, line(rpr));
        const before = await savedXml(page);
        await setTracking(page, true);
        await (await ribbonTool(page, 'Home', 'Clear all formatting')).click();
        await settle(page);
        await type(page, one);
        await press(page, 'Enter');
        await type(page, two);
        const made = await savedXml(page);
        expect(made).toContain('<w:rPrChange ');
        await decideAll(page, 'Reject');
        expect((await savedXml(page)).replace('<w:trackRevisions/>', '')).toBe(before);
        await press(page, 'Control+z');
        expect(await savedXml(page), 'the changes are back').toBe(made);
        await decideAll(page, 'Accept');
        const kept = await savedXml(page);
        expect(kept).not.toMatch(/<w:(ins|del|rPrChange|pPrChange) /);
        expect(kept).toContain(run(one, plain));
        expect(kept).toContain(run(two, plain));
    });
}
