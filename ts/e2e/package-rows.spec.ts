import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, type PackageParts } from './helpers/docx';
import { RED, expectPainted, insertPng, waitForImages } from './helpers/images';

/* Issue #636 — a picture inserted into a document whose relationships part
 * declares nothing yet (`<Relationships xmlns="…"/>`, legal and what a plain
 * producer writes) is in the saved file.
 *
 * The save spliced its new rows in front of a literal `</Relationships>` /
 * `</Types>`. With a self-closing or a prefixed root there is none: the body
 * named `r:embed="rId…"`, the media part was in the package, and no row
 * declared the id — Word calls the file corrupt, and here the picture was
 * gone on reopen.
 *
 * All through the real UI: the File menu's file input opens the package built
 * in code, the toolbar's picture input inserts, the File menu's Save
 * downloads, and the downloaded bytes are opened again. */

const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const RELS_NS = 'http://schemas.openxmlformats.org/package/2006/relationships';
const TYPES_NS = 'http://schemas.openxmlformats.org/package/2006/content-types';
const IMAGE_REL = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships/image';

async function open(page: Page, name: string, bytes: Uint8Array): Promise<void> {
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name,
        mimeType: DOCX,
        buffer: Buffer.from(bytes),
    });
}

/** File → Save, the downloaded package's bytes. */
async function save(page: Page): Promise<Uint8Array> {
    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return new Uint8Array(readFileSync(await (await download).path()));
}

/** Every element with the local name `local`, as its attributes. */
function rows(xml: string, local: string): Array<Record<string, string>> {
    return [...xml.matchAll(new RegExp(`<(?:[\\w.-]+:)?${local}\\s([^>]*?)/?>`, 'g'))].map((m) =>
        Object.fromEntries(
            [...(m[1] as string).matchAll(/([\w:.-]+)\s*=\s*"([^"]*)"/g)].map((a) => [a[1], a[2]]),
        ),
    );
}

const SPELLINGS: Array<{ name: string; parts: PackageParts }> = [
    {
        name: 'a self-closing relationships root',
        parts: { documentRels: `<?xml version="1.0" encoding="UTF-8"?>\r\n<Relationships xmlns="${RELS_NS}"/>` },
    },
    {
        name: 'prefixed relationships and content-types roots',
        parts: {
            documentRels: `<rel:Relationships xmlns:rel="${RELS_NS}"></rel:Relationships>`,
            contentTypes:
                `<ct:Types xmlns:ct="${TYPES_NS}">` +
                '<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
                '<ct:Default Extension="xml" ContentType="application/xml"/>' +
                '<ct:Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>' +
                '</ct:Types>',
        },
    },
];

for (const { name, parts } of SPELLINGS) {
    test(`a picture inserted over ${name} is in the saved package and reopens`, async ({ page }) => {
        test.setTimeout(90_000);
        await boot(page);
        const source = storedDocx(
            documentXml('<w:p><w:r><w:t>before the picture</w:t></w:r></w:p><w:sectPr/>'),
            undefined,
            undefined,
            parts,
        );
        await open(page, 'bare-rels.docx', source);
        await expect.poll(() => documentText(page)).toBe('before the picture');

        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('Control+End');
        await insertPng(page, RED);
        await waitForImages(page, 1);
        await settle(page);
        const saved = await save(page);

        /* The body's id is declared by exactly one row, of the picture type… */
        const body = readZipEntry(saved, 'word/document.xml');
        const embeds = [...body.matchAll(/r:embed="([^"]+)"/g)].map((m) => m[1]);
        expect(embeds, body).toHaveLength(1);
        const rels = readZipEntry(saved, 'word/_rels/document.xml.rels');
        const declared = rows(rels, 'Relationship').filter((r) => r.Id === embeds[0]);
        expect(declared, rels).toHaveLength(1);
        expect(declared[0]?.Type).toBe(IMAGE_REL);
        /* …its target is in the package (`readZipEntry` throws otherwise)… */
        const target = `word/${declared[0]?.Target}`;
        expect(readZipEntry(saved, target)).toContain('PNG');
        /* …and its extension has a content type. */
        const types = readZipEntry(saved, '[Content_Types].xml');
        const extension = target.split('.').pop();
        expect(rows(types, 'Default').find((r) => r.Extension === extension)?.ContentType).toBe('image/png');
        /* The source's own rows are still there, once each. */
        expect(rows(types, 'Override').map((r) => r.PartName)).toEqual(['/word/document.xml']);

        /* Another document in between, so the picture below can only come
           from the file. */
        await open(
            page,
            'other.docx',
            storedDocx(documentXml('<w:p><w:r><w:t>other</w:t></w:r></w:p><w:sectPr/>')),
        );
        await expect.poll(() => documentText(page)).toBe('other');
        await waitForImages(page, 0);
        await open(page, 'saved.docx', saved);
        await expect.poll(() => documentText(page)).toBe('before the picture');
        const [picture] = await waitForImages(page, 1);
        await expectPainted(page, picture!.rect, RED);
    });
}
