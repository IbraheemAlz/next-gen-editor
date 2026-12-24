import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { openFile, saveFile } from './helpers/files';
import { pdfPagePieces } from './helpers/pdf-text';
import { docxPackage, REL, sectPr } from './helpers/picture-docx';
import { partXml } from './helpers/review';

/* Issues #1055 / #1006 - a page number says the page it stands on, wherever it
 * stands: in a paragraph that goes over a page break, in a text box of the
 * text, in one of a footer. What the pages show is read from the exported PDF
 * (the document holds one stored number per field), what F9 stores from the
 * saved file. */

const text = (words: string) => `<w:r><w:t xml:space="preserve">${words}</w:t></w:r>`;
const field = (code: string, stored: number) =>
    `<w:fldSimple w:instr=" ${code} ">${text(String(stored))}</w:fldSimple>`;
const box = (content: string) =>
    '<w:r><w:pict><v:shape style="position:absolute;margin-left:200pt;margin-top:30pt;width:160pt;height:40pt">' +
    `<v:textbox><w:txbxContent><w:p>${content}</w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r>`;

/** Two pages. Every number in the file is a 9, or a 1000. */
const numbered = docxPackage({
    body: [
        `<w:p>${text('One ')}${field('PAGE', 1000)}${text('.')}<w:r><w:br w:type="page"/></w:r>`,
        `${text('Two ')}${field('PAGE', 9)}${text('.')}</w:p>`,
        `<w:p>${text('Host')}${box(text('Boxed ') + field('PAGE', 9) + text('.'))}</w:p>`,
        sectPr(1440, '<w:footerReference w:type="default" r:id="rId9"/>'),
    ].join(''),
    docRels: [['rId9', `${REL}footer`, 'footer1.xml']],
    parts: [
        {
            name: 'word/footer1.xml',
            type: 'application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml',
            xml:
                '<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:v="urn:schemas-microsoft-com:vml">' +
                `<w:p>${text('Foot')}${box(text('Sheet ') + field('PAGE', 9) + text(' of ') + field('NUMPAGES', 9) + text('.'))}</w:p></w:ftr>`,
        },
    ],
});

/** What a reader extracts from each page of the exported PDF. */
async function pages(page: Page): Promise<string[]> {
    await settle(page);
    const bytes = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'EXPORT_PDF', conformance: 'Plain' });
        if (evt.type !== 'PDF_EXPORTED') throw new Error(JSON.stringify(evt));
        return Array.from(evt.bytes as Uint8Array);
    });
    return pdfPagePieces(Buffer.from(bytes)).map((pieces) => pieces.join('').replace(/\n/g, ''));
}

/** The text a part of the saved file stores, field results among it. */
async function stored(page: Page, part: string): Promise<string> {
    const xml = partXml(await saveFile(page), part);
    return [...xml.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>/g)].map((m) => m[1]).join('');
}

test('page numbers over a page break and in text boxes show their page, and F9 stores it', async ({
    page,
}) => {
    await boot(page);
    await openFile(page, { name: 'numbers.docx', mimeType: 'application/zip', buffer: Buffer.from(numbered) });
    const shown = await pages(page);
    expect(shown).toHaveLength(2);
    expect(shown[0]).toContain('One 1.');
    expect(shown[0]).toContain('Sheet 1 of 2.');
    expect(shown[1]).toContain('Two 2.');
    expect(shown[1]).toContain('Boxed 2.');
    expect(shown[1]).toContain('Sheet 2 of 2.');

    /* Shown is not stored. A save writes the numbers of the text, as Word
     * does, and leaves the boxes nobody touched as they are. */
    expect(await stored(page, 'word/document.xml')).toContain('Boxed 9.');
    expect(await stored(page, 'word/footer1.xml')).toContain('Sheet 9 of 9.');

    const input = page.locator('textarea[data-nge-hidden-input]');
    await input.focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    await settle(page);
    await page.keyboard.press('F9');
    await page.keyboard.type('x');
    await settle(page);
    /* The caret was behind "One 1000." and is behind "One 1.". */
    const updated = await stored(page, 'word/document.xml');
    expect(updated).toContain('One 1.x');
    expect(updated).toContain('Two 2.');
    expect(updated).toContain('Boxed 2.');
    expect(await stored(page, 'word/footer1.xml')).toContain('Sheet 1 of 2.');
    expect((await pages(page))[1]).toContain('Sheet 2 of 2.');

    /* The typing, then the update: one step. */
    await input.focus();
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await stored(page, 'word/document.xml')).toContain('Boxed 9.');
    expect(await stored(page, 'word/footer1.xml')).toContain('Sheet 9 of 9.');
});
