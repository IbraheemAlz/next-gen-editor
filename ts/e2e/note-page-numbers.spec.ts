import { expect, test, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { openFile } from './helpers/files';
import { DOCX_MIME } from './helpers/tables';
import { appendStoredEntry } from './zip-append';

/* Issues #237 / #319 - notes whose numbers only the pages know: footnotes that
 * count anew on each page, and a note in a footer, which is read behind the
 * text of its page. What a screen reader is told follows the pages, also those
 * that are laid out only when somebody scrolls there. Everything else about
 * these numbers: `note_order_tests.rs`. */

const TYPES = 'application/vnd.openxmlformats-officedocument.wordprocessingml';
const RELS = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
const PACKAGE = 'http://schemas.openxmlformats.org/package/2006';
const W = 'http://schemas.openxmlformats.org/wordprocessingml/2006/main';

/** A package with these parts beside its text, each of its kind. */
function withParts(body: string, parts: Record<string, string>): Buffer {
    const names = Object.keys(parts);
    const types = names.map((n) => {
        const type = `${TYPES}.${n}+xml`;
        return `<Override PartName="/word/${n}.xml" ContentType="${type}"/>`;
    });
    const main = `<Override PartName="/word/document.xml" ContentType="${TYPES}.document.main+xml"/>`;
    const rels = names.map(
        (n) => `<Relationship Id="r-${n}" Type="${RELS}/${n}" Target="${n}.xml"/>`,
    );
    let zip = storedDocx(documentXml(body), undefined, undefined, {
        contentTypes:
            `<Types xmlns="${PACKAGE}/content-types">` +
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
            `<Default Extension="xml" ContentType="application/xml"/>${main}${types.join('')}</Types>`,
        documentRels: `<Relationships xmlns="${PACKAGE}/relationships">${rels.join('')}</Relationships>`,
    });
    for (const [name, xml] of Object.entries(parts)) {
        zip = appendStoredEntry(zip, `word/${name}.xml`, new TextEncoder().encode(xml));
    }
    return Buffer.from(zip);
}

const reference = (id: number): string => `<w:r><w:footnoteReference w:id="${id}"/></w:r>`;

const notes = (count: number): string => {
    const note = (_: unknown, i: number): string =>
        `<w:footnote w:id="${i + 1}"><w:p><w:r><w:footnoteRef/></w:r>` +
        `<w:r><w:t xml:space="preserve"> Note ${i + 1}</w:t></w:r></w:p></w:footnote>`;
    return `<w:footnotes xmlns:w="${W}">${Array.from({ length: count }, note).join('')}</w:footnotes>`;
};

/** A page for each of `pages`, referring to its notes. */
const text = (pages: number[][]): string =>
    pages
        .map((ids, i) => {
            const pPr = i > 0 ? '<w:pPr><w:pageBreakBefore/></w:pPr>' : '';
            return `<w:p>${pPr}<w:r><w:t>Text</w:t></w:r>${ids.map(reference).join('')}</w:p>`;
        })
        .join('');

/** What the screen reader is told: per note of the file its number, and the
 *  numbers at the references in the text. */
const told = (page: Page): Promise<{ notes: string[]; references: string[] }> =>
    page.locator('.a11y-mirror').evaluate((root) => {
        const all = (css: string): Element[] => [...root.querySelectorAll(css)];
        return {
            notes: all('[role="doc-footnote"]')
                .map((n) => [Number(n.id.split('-').pop()), n.getAttribute('aria-label')])
                .sort(([a], [b]) => Number(a) - Number(b))
                .map(([, label]) => String(label).replace('Footnote ', '')),
            references: all(':scope > p [role="doc-noteref"]').map((r) => r.textContent ?? ''),
        };
    });

test('on the way down a document its notes get the numbers of their pages', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    const pages = Array.from({ length: 24 }, (_, i) => [2 * i + 1, 2 * i + 2]);
    const settings =
        `<w:settings xmlns:w="${W}"><w:footnotePr><w:numRestart w:val="eachPage"/>` +
        '</w:footnotePr></w:settings>';
    const buffer = withParts(text(pages), { footnotes: notes(48), settings });
    await openFile(page, { name: 'notes.docx', mimeType: DOCX_MIME, buffer });
    await settle(page);

    /* The first pages are laid out. Far below, the text says the number. */
    const before = await told(page);
    expect(before.notes.slice(0, 4)).toEqual(['1', '2', '1', '2']);
    expect(before.notes.slice(-2)).toEqual(['47', '48']);
    expect(before.references).toEqual(before.notes);

    /* Scrolling is no edit, and the numbers follow it. */
    const box = (await page.locator('.editor-viewport').boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await expect
        .poll(
            async () => {
                await page.mouse.wheel(0, 3000);
                return (await told(page)).notes.slice(-2);
            },
            { timeout: 60_000 },
        )
        .toEqual(['1', '2']);
    const after = await told(page);
    expect(after.notes).toEqual(pages.flatMap(() => ['1', '2']));
    expect(after.references).toEqual(after.notes);
});

test('the note of a footer has the number behind those of its page', async ({ page }) => {
    await boot(page);
    const sectPr =
        `<w:sectPr><w:footerReference w:type="default" r:id="r-footer" xmlns:r="${RELS}"/>` +
        '<w:pgSz w:w="11906" w:h="16838"/>' +
        '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>';
    const footer = `<w:ftr xmlns:w="${W}"><w:p><w:r><w:t>Foot</w:t></w:r>${reference(3)}</w:p></w:ftr>`;
    const buffer = withParts(text([[1, 2], [4]]) + sectPr, { footnotes: notes(4), footer });
    await openFile(page, { name: 'footer.docx', mimeType: DOCX_MIME, buffer });
    await settle(page);
    expect(await told(page)).toEqual({ notes: ['1', '2', '3', '4'], references: ['1', '2', '4'] });
});
