import { test, expect } from '@playwright/test';
import { count, editorPage, pasteKeys, putOnClipboard, savedXml } from './helpers/clipboard';

/* Issue #1042 — Word, Excel and most pages keep their look in the rules of a
 * `<style>` sheet, and the element only names a class. Pasted through the
 * system clipboard with the keyboard, and opened from a file; the look is read
 * from the saved document. */

const EXCEL =
    '<html><head><style>\r\n<!--table\r\n\t{mso-displayed-decimal-separator:"\\.";}\r\n' +
    'td\r\n\t{padding:1px;\r\n\tcolor:black;\r\n\tfont-size:11.0pt;\r\n' +
    '\tfont-family:Calibri, sans-serif;\r\n\tvertical-align:bottom;\r\n\tborder:none;}\r\n' +
    '.xl65\r\n\t{font-weight:700;\r\n\tborder:.5pt solid windowtext;\r\n\tbackground:yellow;}\r\n' +
    '-->\r\n</style></head><body>' +
    "<table border=0 cellpadding=0 cellspacing=0 width=128 style='border-collapse:collapse'>" +
    " <col width=64 span=2 style='width:48pt'>\r\n<!--StartFragment-->\r\n" +
    '<tr height=20><td height=20 class=xl65 width=64>Item</td><td width=64>Pen<br>\r\n' +
    '    blue</td></tr>\r\n<!--EndFragment-->\r\n</table></body></html>';

test('the classes of a copied sheet dress its cells', async ({ context }) => {
    const page = await editorPage(context);
    await putOnClipboard(page, EXCEL, 'Item\t"Pen\nblue"');
    await pasteKeys(page);
    const xml = await savedXml(page);
    const cells = xml.split('</w:tc>');
    expect(cells[0]).toContain('w:fill="FFFF00"');
    expect(cells[0]).toMatch(/<w:tcBorders>.*w:val="single"/s);
    expect(cells[0]).toMatch(/<w:b\/>.*Item/s);
    expect(cells[0]).toContain('w:ascii="Calibri"');
    expect(cells[1]).not.toContain('FFFF00');
    expect(cells[1]).not.toContain('<w:b/>');
    expect(count(cells[1]!, '<w:br/>')).toBe(1);
});

test('an opened page has the look of its sheet, and what it hides stays out', async ({
    context,
}) => {
    const page = await editorPage(context);
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'page.html',
        mimeType: 'text/html',
        buffer: Buffer.from(
            '<!DOCTYPE html><html><head><style>.lead{color:#c00000;font-style:italic}' +
                'p.gone{display:none} nav a{color:#00ff00}</style></head><body>' +
                '<p class="lead">Lead text</p><p class="gone">secret</p>' +
                '<p style="color:#0000ff" class="lead">Blue</p></body></html>',
            'utf8',
        ),
    });
    await expect(page.locator('.a11y-mirror')).toContainText('Blue', { timeout: 15_000 });
    const xml = await savedXml(page);
    expect(xml).toMatch(/<w:i\/>.*w:val="C00000".*Lead text/s);
    expect(xml).not.toContain('secret');
    expect(xml).toMatch(/w:val="0000FF"[^]*Blue/);
});
