import { expect, test, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import { downloaded, openFile } from './helpers/files';
import { docxPackage, NS, REL, XML } from './helpers/picture-docx';

/* Issues #1173 / #279 — what a browser shows of an exported HTML file: the
 * document's paragraphs where the page has them, and every section's header. */

const PX = 96 / 72;
/** The text of an A4 page between margins of an inch. */
const TEXT = 451.3 * PX;

const styles =
    `${XML}<w:styles ${NS}><w:docDefaults><w:rPrDefault><w:rPr>` +
    '<w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Arial"/><w:sz w:val="22"/><w:szCs w:val="22"/>' +
    '<w:lang w:val="en-GB" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr>' +
    '<w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>' +
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
    '<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/>' +
    '<w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:jc w:val="center"/></w:pPr>' +
    '<w:rPr><w:sz w:val="56"/><w:szCs w:val="56"/></w:rPr></w:style>' +
    '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
    '<w:pPr><w:spacing w:before="240" w:after="0"/><w:outlineLvl w:val="0"/></w:pPr>' +
    '<w:rPr><w:color w:val="2F5496"/><w:sz w:val="32"/></w:rPr></w:style></w:styles>';

const numbering =
    `${XML}<w:numbering ${NS}><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/>` +
    '<w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/>' +
    '<w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum>' +
    '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>';

const p = (text: string, props = '', run = ''): string =>
    `<w:p><w:pPr>${props}</w:pPr><w:r><w:rPr>${run}</w:rPr><w:t xml:space="preserve">${text}</w:t></w:r></w:p>`;

const section = (header: string): string =>
    `<w:sectPr><w:headerReference w:type="default" r:id="${header}"/><w:pgSz w:w="11906" w:h="16838"/>` +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

const HEADER = 'application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml';
const head = (n: number): { name: string; type: string; xml: string } => ({
    name: `word/header${n}.xml`,
    type: HEADER,
    xml: `${XML}<w:hdr ${NS}>${p(`Head ${n}`)}</w:hdr>`,
});

const list = '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>';

const report = (): Uint8Array =>
    docxPackage({
        body:
            p('Report', '<w:pStyle w:val="Title"/>') +
            p('Aim', '<w:pStyle w:val="Heading1"/>') +
            p('First text.') +
            p('Second text.', '<w:ind w:left="567"/>') +
            p('فقرة عربية', '<w:bidi/><w:ind w:left="720"/>', '<w:rtl/>') +
            p('One', list) +
            p('Two', list) +
            `<w:p><w:pPr><w:shd w:val="clear" w:color="auto" w:fill="FFF2CC"/>${section('rId4')}</w:pPr>` +
            '<w:r><w:t>Shaded.</w:t></w:r></w:p>' +
            p('Another section.') +
            section('rId5'),
        docRels: [
            ['rId1', `${REL}styles`, 'styles.xml'],
            ['rId2', `${REL}numbering`, 'numbering.xml'],
            ['rId4', `${REL}header`, 'header1.xml'],
            ['rId5', `${REL}header`, 'header2.xml'],
        ],
        styles,
        numbering,
        parts: [head(1), head(2)],
    });

/** File > Export > HTML. */
async function exported(page: Page): Promise<string> {
    const { name, bytes } = await downloaded(page, async () => {
        await page.locator('.nge-fm__trigger').click();
        for (const entry of ['Export', 'HTML']) {
            await page.locator('.nge-fm__item').filter({ hasText: entry }).last().click();
        }
    });
    expect(name).toMatch(/\.html$/);
    return bytes.toString('utf8');
}

interface Shown {
    text: string;
    tag: string;
    /** Of its text, from the left edge of the page's text, in CSS pixels. */
    left: number;
    right: number;
    top: number;
    bottom: number;
    size: number;
}

/** Every paragraph as the browser lays it out. */
const shown = (page: Page): Promise<Shown[]> =>
    page.evaluate(() => {
        const edge =
            document.body.getBoundingClientRect().left +
            parseFloat(getComputedStyle(document.body).paddingLeft);
        const all = document.querySelectorAll<HTMLElement>('p,h1,h2,li');
        return Array.from(all, (e) => {
            const range = document.createRange();
            range.selectNodeContents(e);
            const text = range.getBoundingClientRect();
            const box = e.getBoundingClientRect();
            return {
                text: e.textContent ?? '',
                tag: e.localName,
                left: text.left - edge,
                right: text.right - edge,
                top: box.top,
                bottom: box.bottom,
                size: parseFloat(getComputedStyle(e).fontSize),
            };
        });
    });

test('an exported page has its paragraphs where the document has them', async ({ page, context }) => {
    test.setTimeout(120_000);
    await boot(page);
    await openFile(page, {
        name: 'report.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(report()),
    });
    const html = await exported(page);
    expect(html).not.toContain('data-nge');

    const file = await context.newPage();
    await file.setViewportSize({ width: 1000, height: 1200 });
    await file.setContent(html);
    const all = await shown(file);
    const of = (text: string): Shown => all.find((s) => s.text === text)!;
    expect(all.map((s) => s.text)).toEqual([
        'Head 1',
        'Report',
        'Aim',
        'First text.',
        'Second text.',
        'فقرة عربية',
        'One',
        'Two',
        'Shaded.',
        'Head 2',
        'Another section.',
    ]);
    const near = (a: number, b: number): void => expect(Math.abs(a - b)).toBeLessThan(1);

    /* The page: as wide as the text, in its language. */
    const body = await file.evaluate(() => ({
        width: parseFloat(getComputedStyle(document.body).width),
        lang: document.documentElement.lang,
        scrolls: document.documentElement.scrollWidth > window.innerWidth,
    }));
    near(body.width, TEXT);
    expect([body.lang, body.scrolls]).toEqual(['en-GB', false]);

    /* A style's middle and size; a heading has no browser's margins. */
    const title = of('Report');
    near((title.left + title.right) / 2, TEXT / 2);
    near(title.size, 28 * PX);
    near(of('Aim').top - title.bottom, 12 * PX);
    near(of('First text.').top - of('Aim').bottom, 0);
    near(of('Second text.').top - of('First text.').bottom, 8 * PX);

    /* Indents, the right-to-left one from the right; a list's own. */
    near(of('First text.').left, 0);
    near(of('Second text.').left, 28.35 * PX);
    near(of('فقرة عربية').right, TEXT - 36 * PX);
    near(of('One').left, 36 * PX);
    near(of('Two').top - of('One').bottom, 8 * PX);

    const looks = await file.evaluate(() => {
        const at = (text: string): Element =>
            Array.from(document.querySelectorAll('p')).find((e) => e.textContent === text)!;
        return {
            shaded: getComputedStyle(at('Shaded.')).backgroundColor,
            dir: getComputedStyle(at('فقرة عربية')).direction,
            bands: Array.from(document.querySelectorAll('header'), (h) => h.getAttribute('aria-label')),
        };
    });
    expect(looks).toEqual({
        shaded: 'rgb(255, 242, 204)',
        dir: 'rtl',
        bands: [null, 'Section 2, header'],
    });

    /* The file is a document of the editor again. */
    await openFile(page, { name: 'a.html', mimeType: 'text/html', buffer: Buffer.from(html) });
    const mirror = page.locator('[role="document"]').first();
    await expect(mirror.getByRole('heading', { name: 'Aim' })).toHaveCount(1);
    await expect(mirror).toContainText('Another section.');
});
