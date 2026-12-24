import { expect, test } from '@playwright/test';
import { copyKeys, count, editorPage, pasteKeys, savedXml } from './helpers/clipboard';
import { waitForImages } from './helpers/images';
import { docxPackage, png, REL, sectPr } from './helpers/picture-docx';
import { openDocx } from './helpers/tables';

/* Issue #1089 — a picture that is copied keeps its border, its shadow and its
 * place beside the text, in its document and in another one. */

test.use({ viewport: { width: 1280, height: 1400 } });

const picture =
    '<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" ' +
    'relativeHeight="251658240" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">' +
    '<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="margin"><wp:align>right</wp:align></wp:positionH>' +
    '<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>' +
    '<wp:extent cx="1828800" cy="914400"/><wp:effectExtent l="19050" t="19050" r="19050" b="19050"/>' +
    '<wp:wrapSquare wrapText="bothSides"/><wp:docPr id="3" name="Picture 3" descr="A red field"/>' +
    '<wp:cNvGraphicFramePr/><a:graphic>' +
    '<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr>' +
    '<pic:cNvPr id="3" name="field.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill>' +
    '<a:blip r:embed="rId5"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm>' +
    '<a:off x="0" y="0"/><a:ext cx="1828800" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/>' +
    '</a:prstGeom><a:ln w="28575"><a:solidFill><a:srgbClr val="1F4E79"/></a:solidFill></a:ln><a:effectLst>' +
    '<a:outerShdw blurRad="50800" dist="38100" dir="2700000"><a:srgbClr val="000000"><a:alpha val="40000"/>' +
    '</a:srgbClr></a:outerShdw></a:effectLst></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:anchor>' +
    '</w:drawing></w:r>';

const TEXT = 'The text runs beside the picture, line after line, for as long as the picture is high. ';

const source = (): Uint8Array =>
    docxPackage({
        body:
            `<w:p>${picture}<w:r><w:t xml:space="preserve">${TEXT.repeat(4)}</w:t></w:r></w:p>` +
            sectPr(1440),
        docRels: [['rId5', `${REL}image`, 'media/image1.png']],
        media: [['word/media/image1.png', png(64, 32, [208, 32, 32])]],
    });

test('a picture keeps its border, its shadow and its place in another document', async ({ context }) => {
    test.setTimeout(120_000);
    const a = await editorPage(context);
    await openDocx(a, 'picture.docx', source());
    const [was] = await waitForImages(a, 1);
    await a.locator('textarea').first().focus();
    await a.keyboard.press('Control+a');
    /* What any other program reads of it. */
    const html = (await copyKeys(a, 'data-nge-object'))['text/html'] ?? '';
    expect(html).toContain('align="right"');
    expect(html).toContain('float:right');
    expect(html).toContain('border:3px solid #1f4e79');

    const b = await editorPage(context, 'Here: ');
    await pasteKeys(b);
    const [now] = await waitForImages(b, 1);
    expect([now!.width_emu, now!.height_emu]).toEqual([was!.width_emu, was!.height_emu]);
    /* At the right margin, the text beside it. */
    expect(Math.abs(now!.rect.x - was!.rect.x)).toBeLessThanOrEqual(1);
    for (let time = 0; time < 2; time++) {
        const xml = await savedXml(b);
        for (const kept of ['wp:wrapSquare', '1F4E79', 'a:outerShdw', 'descr="A red field"']) {
            expect(xml, kept).toContain(kept);
        }
        expect(count(xml, '<w:drawing>')).toBe(time + 1);
        /* And a second one of it in the same document. */
        if (time === 0) {
            await b.keyboard.press('Control+End');
            await pasteKeys(b);
            await waitForImages(b, 2);
        }
    }
});
