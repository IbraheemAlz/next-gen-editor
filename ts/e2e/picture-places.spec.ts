import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, settle } from './helpers/editor';
import { pageCard } from './helpers/bands';
import { protectionSettingsXml, readZipEntry } from './helpers/docx';
import { clickRect, images, type Img } from './helpers/images';
import { savePackage, type Framed } from './helpers/framed-pictures';
import {
    REL,
    XML,
    NS,
    docxPackage,
    floatingPictureRun,
    pictureRun,
    png,
    sectPr,
} from './helpers/picture-docx';
import { UNFRAMED, handle, pull, share, startCrop, tool, undoButton } from './helpers/picture-tools';
import { openDocx } from './helpers/tables';

/* Issue #853 — the picture's tools work wherever a picture stands: in a table
 * cell, a header, a footnote being edited, a text box; and in a protected
 * document they are off. Real clicks and drags on the page, the engine's
 * picture rects, the saved part. */

/* Tall enough for a whole page: the footnote stands at its foot. */
test.use({ viewport: { width: 1280, height: 1600 } });

const text = (s: string): string => `<w:p><w:r><w:t xml:space="preserve">${s}</w:t></w:r></w:p>`;
const picture: [string, Uint8Array] = ['word/media/image1.png', png(64, 32, [32, 176, 64])];
const pictureRel: [string, string, string] = ['rId5', `${REL}image`, 'media/image1.png'];

interface Place {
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

const PLACES: Place[] = [
    {
        name: 'a table cell',
        part: 'word/document.xml',
        docx: () =>
            docxPackage({
                body:
                    text('Above') +
                    '<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr>' +
                    '<w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid><w:tr>' +
                    `<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>${text('left')}</w:tc>` +
                    `<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p>${pictureRun('rId5')}</w:p></w:tc>` +
                    `</w:tr></w:tbl>${text('Below')}${sectPr(1440)}`,
                docRels: [pictureRel],
                media: [picture],
            }),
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
                page.getByRole('button', { name: 'Close footnote editing' }),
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
                            '../../crates/format-docx/tests/fixtures/text_box_pictures.docx',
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
async function pictureOf(page: Page, place: Pick<Place, 'story'>): Promise<Framed> {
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

async function open(page: Page, docx: Uint8Array): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await openDocx(page, 'place.docx', docx);
    await settle(page);
}

async function selectIn(page: Page, place: Place): Promise<Framed> {
    const img = await pictureOf(page, place);
    await clickRect(page, img.rect);
    await expect(page.locator('.image-handles')).toBeVisible();
    return img;
}

for (const place of PLACES) {
    test(`crop and turn a picture in ${place.name}, undo, save and reopen`, async ({ page }) => {
        test.setTimeout(60_000);
        await boot(page);
        await open(page, place.docx());
        await place.enter(page);
        const before = await selectIn(page, place);
        const now = async () => {
            const p = await pictureOf(page, place);
            return { rect: p.rect, framing: p.framing, size: [p.width_emu, p.height_emu] };
        };
        const original = await now();
        expect(original.framing).toEqual(UNFRAMED);

        /* The right quarter off. */
        await startCrop(page);
        const width = (await page.locator('.image-crop').boundingBox())!.width;
        await pull(page, handle('e'), -width / 4, 0);
        await page.keyboard.press('Enter');
        await expect
            .poll(async () => (await now()).framing?.crop_right ?? 0)
            .toBeGreaterThan(20_000);
        const cropped = await now();
        share(cropped.framing?.crop_right, 25_000);
        expect(cropped.size[0]! / before.width_emu).toBeCloseTo(0.75, 1);
        expect(cropped.size[1]).toBe(before.height_emu);

        await tool(page, 'Rotate right 90°').click();
        await expect.poll(async () => (await now()).framing?.rotation).toBe(90 * 60_000);
        const turned = await now();

        /* Each was one step, and undo gives back exactly what was there. */
        await page.keyboard.press('Control+z');
        await expect.poll(now).toEqual(cropped);
        await page.keyboard.press('Control+z');
        await expect.poll(now).toEqual(original);
        await expect(undoButton(page)).toBeDisabled();
        await page.keyboard.press('Control+y');
        await page.keyboard.press('Control+y');
        await expect.poll(now).toEqual(turned);

        const saved = await savePackage(page);
        const xml = readZipEntry(saved, place.part);
        expect(xml).toMatch(/<a:srcRect r="2[45]\d{3}"\/>/);
        expect(xml).toMatch(/<a:xfrm rot="5400000">/);
        await open(page, saved);
        await place.enter(page);
        await expect.poll(now).toEqual(turned);
    });
}

test('a protected document: the tools say why they are off, and nothing moves', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await open(
        page,
        docxPackage({
            body:
                `<w:p>${floatingPictureRun('rId5', { x: 914_400, y: 914_400, cx: 1_828_800, cy: 914_400, id: 3 })}` +
                `<w:r><w:t>Read only</w:t></w:r></w:p>${sectPr(1440)}`,
            docRels: [pictureRel, ['rId9', `${REL}settings`, 'settings.xml']],
            settings: protectionSettingsXml('readOnly'),
            media: [picture],
        }),
    );
    await expect(page.locator('.nge-protection')).toBeVisible();
    const before = await selectIn(page, PLACES[0]!);
    for (const name of [
        'Crop',
        'Rotate left 90°',
        'Rotate right 90°',
        'Flip horizontal',
        'Flip vertical',
        'Size…',
        'Reset',
    ]) {
        await expect(tool(page, name)).toBeDisabled();
        await expect(tool(page, name)).toHaveAttribute('title', /protected|read-only|read only/i);
    }
    /* Neither the handles, nor the picture itself, nor the arrow keys. */
    await expect(page.locator('.image-handles')).toHaveAttribute('data-locked', 'true');
    if ((await page.locator('.image-rotate').count()) > 0) {
        await pull(page, '.image-rotate', 60, 60);
    }
    await pull(page, '.image-handles', 80, 40);
    await page.keyboard.press('ArrowRight');
    await settle(page);
    const after = await pictureOf(page, {});
    expect(after.rect).toEqual(before.rect);
    expect(after.framing).toEqual(before.framing);
    await expect(undoButton(page)).toBeDisabled();
});
