import { expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { ribbonTool, settle } from './editor';
import { pageCard } from './bands';
import { clickRect, images, type Img } from './images';
import type { Framed } from './framed-pictures';
import { REL, XML, NS, docxPackage, pictureRun, png, sectPr } from './picture-docx';
import { openDocx } from './tables';

/* One small package for every place a picture can stand in: a table cell, a
 * header, a footnote being edited, a text box; and the way to the picture
 * there through the real mouse. A spec that uses them needs a window as tall
 * as a page (1280 x 1600): the footnote stands at its foot. */

const text = (s: string): string => `<w:p><w:r><w:t xml:space="preserve">${s}</w:t></w:r></w:p>`;
export const picture: [string, Uint8Array] = ['word/media/image1.png', png(64, 32, [32, 176, 64])];
export const pictureRel: [string, string, string] = ['rId5', `${REL}image`, 'media/image1.png'];

export interface Place {
    name: string;
    /** The part the picture is saved in. */
    part: string;
    docx: () => Uint8Array;
    /** Opens the story the picture stands in. */
    enter: (page: Page) => Promise<void>;
    /** `ImageRect.story_rid` of the picture, for a text box's. */
    story?: string;
}

const nothing = async (): Promise<void> => {};

/** Two cells of `w` twips each, `content` in the second. */
const table = (w: number, content: string): string => {
    const cell = (inside: string): string =>
        `<w:tc><w:tcPr><w:tcW w:w="${w}" w:type="dxa"/></w:tcPr>${inside}</w:tc>`;
    return (
        '<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr>' +
        `<w:tblGrid><w:gridCol w:w="${w}"/><w:gridCol w:w="${w}"/></w:tblGrid>` +
        `<w:tr>${cell(text('left'))}${cell(content)}</w:tr></w:tbl>`
    );
};
const inTable = (tables: string): Uint8Array =>
    docxPackage({
        body: `${text('Above')}${tables}${text('Below')}${sectPr(1440)}`,
        docRels: [pictureRel],
        media: [picture],
    });
const pictureLine = `<w:p>${pictureRun('rId5')}</w:p>`;

export const PLACES: Place[] = [
    {
        name: 'a table cell',
        part: 'word/document.xml',
        docx: () => inTable(table(4000, pictureLine)),
        enter: nothing,
    },
    {
        name: 'a table in a table cell',
        part: 'word/document.xml',
        docx: () => inTable(table(4400, table(1900, pictureLine) + text('under it'))),
        enter: nothing,
    },
    {
        name: 'a header',
        part: 'word/header1.xml',
        docx: () =>
            docxPackage({
                body:
                    text('Body') + sectPr(2880, '<w:headerReference w:type="default" r:id="rId7"/>'),
                docRels: [['rId7', `${REL}header`, 'header1.xml']],
                header: { xml: `<w:p>${pictureRun('rId5')}</w:p>`, rels: [pictureRel] },
                media: [picture],
            }),
        enter: async (page) => {
            const card = await pageCard(page, 0);
            await page.mouse.dblclick((card.left + card.right) / 2, card.top + 60);
            await expect(page.locator('.story-band')).toHaveCount(1);
        },
    },
    {
        name: 'a footnote',
        part: 'word/footnotes.xml',
        docx: () =>
            docxPackage({
                body:
                    '<w:p><w:r><w:t>Body</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>' +
                    sectPr(1440),
                docRels: [['rId8', `${REL}footnotes`, 'footnotes.xml']],
                parts: [
                    {
                        name: 'word/footnotes.xml',
                        type: 'application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml',
                        xml:
                            `${XML}<w:footnotes ${NS}><w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r>` +
                            `<w:r><w:t xml:space="preserve"> See </w:t></w:r>${pictureRun('rId5')}</w:p></w:footnote></w:footnotes>`,
                        rels: [pictureRel],
                    },
                ],
                media: [picture],
            }),
        enter: async (page) => {
            /* The note's one line, as high as its picture, ends at the bottom
               margin, one inch up. */
            const card = await pageCard(page, 0);
            await page.mouse.click(card.left + 96 + 4, card.bottom - 96 - 20);
            await expect(
                await ribbonTool(page, 'References', 'Close footnote editing'),
            ).toBeVisible();
        },
    },
    {
        name: 'a text box',
        part: 'word/document.xml',
        docx: () =>
            new Uint8Array(
                readFileSync(
                    fileURLToPath(
                        new URL(
                            '../../../crates/format-docx/tests/fixtures/text_box_pictures.docx',
                            import.meta.url,
                        ),
                    ),
                ),
            ),
        enter: nothing,
        story: '1@0',
    },
];

/** The picture of `place`, once the engine lists it. */
export async function pictureOf(page: Page, place: Pick<Place, 'story'>): Promise<Framed> {
    let found: Img | undefined;
    await expect
        .poll(async () => {
            const all = (await images(page)) as Array<Img & { story_rid?: string }>;
            found = place.story ? all.find((i) => i.story_rid === place.story) : all[0];
            return found !== undefined;
        })
        .toBe(true);
    return found as Framed;
}

export async function open(page: Page, docx: Uint8Array): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await openDocx(page, 'place.docx', docx);
    await settle(page);
}

export async function selectIn(page: Page, place: Pick<Place, 'story'>): Promise<Framed> {
    const img = await pictureOf(page, place);
    await clickRect(page, img.rect);
    await expect(page.locator('.image-handles')).toBeVisible();
    return img;
}
