import { test, expect, type Page } from '@playwright/test';
import { count, editorPage, flavours, pasteKeys, savedXml } from './helpers/clipboard';
import { documentXml, storedDocx } from './helpers/docx';
import { settle } from './helpers/editor';
import { openDocx } from './helpers/tables';

/* Issue #914 — a cut takes the hidden text out with the passage around it.
 * The clipboard never holds it (#857), and the paste of that cut brings it
 * back all the same; another document gets what the clipboard says. */

test.use({ viewport: { width: 1280, height: 1400 } });

const run = (text: string, rpr = ''): string =>
    `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
const BODY =
    `<w:p>${run('before ')}${run('SECRET', '<w:vanish/>')}${run('after')}</w:p>` +
    `<w:p>${run('wide', '<w:spacing w:val="60"/><w:w w:val="150"/><w:position w:val="12"/>')}</w:p>` +
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>';

async function cutAll(page: Page): Promise<void> {
    await page.bringToFront();
    await page.locator('textarea').first().focus();
    await page.keyboard.press('Control+a');
    await settle(page);
    await page.keyboard.press('Control+x');
    await expect
        .poll(async () => (await flavours(page))['text/html'] ?? '', { timeout: 10_000 })
        .toContain('before');
    await settle(page);
}

for (const prefetched of [true, false]) {
    test(`a cut and its paste keep the hidden text (${prefetched ? 'copied ahead' : 'copied on the key'})`, async ({
        context,
    }) => {
        const a = await editorPage(context);
        await openDocx(a, 'hidden.docx', storedDocx(documentXml(BODY)));
        if (prefetched) {
            /* The copy the page makes ahead of the key (#57). */
            await a.locator('textarea').first().focus();
            await a.keyboard.press('Control+a');
            await expect
                .poll(() => a.evaluate(() => (window as any).__clipboardPrefetch.stats().warm))
                .toBe(true);
        } else {
            await a.evaluate(() => (window as any).__clipboardPrefetch.invalidate());
        }
        await cutAll(a);
        const all = Object.values(await flavours(a)).join('\n');
        expect(all).not.toContain('SECRET');
        expect(await savedXml(a)).not.toContain('SECRET');

        await pasteKeys(a);
        const own = await savedXml(a);
        expect(count(own, 'SECRET')).toBe(1);
        expect(own).toMatch(/<w:vanish\/>[^]*?SECRET/);
        expect(own).toMatch(/<w:spacing w:val="60"\/>/);
        expect(own).toMatch(/<w:w w:val="150"\/>/);
        expect(own).toMatch(/<w:position w:val="12"\/>/);
        /* Not there for the reader. */
        await expect(a.locator('.a11y-mirror')).not.toContainText('SECRET');

        const b = await editorPage(context);
        await pasteKeys(b);
        const other = await savedXml(b);
        expect(other).not.toContain('SECRET');
        expect(other).toContain('before ');
        expect(other).toMatch(/<w:w w:val="150"\/>/);
    });
}
