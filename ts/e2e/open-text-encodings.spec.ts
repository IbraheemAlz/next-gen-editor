import { expect, test, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import { exportAs, openFile } from './helpers/files';

/* Issue #398 — text files as Windows programs without Unicode wrote them,
 * opened through File > Open. */

const paragraphs = (page: Page) => page.locator('.a11y-mirror > p');

/** The bytes of `text` in one of the browser's own encodings. */
async function encoded(page: Page, text: string, encoding: string): Promise<Buffer> {
    const bytes = await page.evaluate(
        ([text, encoding]) => {
            const decoder = new TextDecoder(encoding);
            const table = new Map<string, number>();
            for (let b = 0; b < 256; b += 1) table.set(decoder.decode(new Uint8Array([b])), b);
            return [...text!].map((c) => table.get(c)!);
        },
        [text, encoding],
    );
    expect(bytes).not.toContain(undefined);
    return Buffer.from(bytes);
}

test('an Arabic Windows .txt shows its letters and is saved as UTF-8', async ({ page }) => {
    await boot(page);
    const text = 'السلام عليكم ورحمة الله،\r\nهل وصلتكم الرسالة؟\r\nPage 2\r\n';
    const buffer = await encoded(page, text, 'windows-1256');
    await openFile(page, { name: 'letter.txt', mimeType: 'text/plain', buffer });
    await expect(paragraphs(page)).toHaveText([
        'السلام عليكم ورحمة الله،',
        'هل وصلتكم الرسالة؟',
        'Page 2',
    ]);
    await expect(paragraphs(page).nth(1)).toHaveAttribute('dir', 'rtl');
    await expect(paragraphs(page).nth(2)).toHaveAttribute('dir', 'ltr');

    const saved = await exportAs(page, 'Plain Text');
    expect(saved.toString('utf8')).toBe(text.replaceAll('\r\n', '\n').trimEnd());
});

test('a French Windows .txt keeps its accents', async ({ page }) => {
    await boot(page);
    const text = 'À l’École, déjà vu : « Noël », 5 €';
    const buffer = await encoded(page, text, 'windows-1252');
    await openFile(page, { name: 'lettre.txt', mimeType: 'text/plain', buffer });
    await expect(paragraphs(page)).toHaveText([text]);
});

test('a page is read in the encoding it names, also one only the browser knows', async ({
    page,
}) => {
    await boot(page);
    for (const [name, text] of [
        ['windows-1256', 'كتاب 7'],
        ['koi8-r', 'Привет, мир'],
        ['windows-1254', 'Işık ağır, Şişli'],
    ] as const) {
        const html =
            `<html><head><meta http-equiv=Content-Type content="text/html; charset=${name}">` +
            `</head><body><p>${text}</p></body></html>`;
        const buffer = await encoded(page, html, name);
        await openFile(page, { name: 'page.html', mimeType: 'text/html', buffer });
        await expect(paragraphs(page)).toHaveText([text]);
    }
});
