import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { openFile, saveFile } from './helpers/files';
import { expectNoMessage } from './helpers/messages';

/* Issue #1200 — "Align left", "Align right" and the two indent boxes mean a
 * side of the page. A selection with Arabic and English in it holds both
 * directions: the start of one paragraph is the end of the other, and one
 * click used to send them to opposite sides, with a button that looked
 * pressed for a side only half of them stood at.
 *
 * Real UI: the file through File > Open, Ctrl+A, the ribbon, File > Save.
 * Evidence: the buttons' own state and the saved `word/document.xml`. */

test.use({ viewport: { width: 1400, height: 1000 } });

const ENGLISH = '<w:p><w:r><w:t>English words</w:t></w:r></w:p>';
const ARABIC = '<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>كلمات عربية</w:t></w:r></w:p>';

async function openMixed(page: Page): Promise<void> {
    await boot(page);
    const bytes = storedDocx(documentXml(`${ENGLISH}${ARABIC}${ENGLISH}<w:sectPr/>`));
    await page.locator('.nge-fm__trigger').click();
    await openFile(page, {
        name: 'mixed.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(bytes),
    });
    await expectNoMessage(page.locator('.nge-fm__error'));
    await expect(page.locator('.a11y-mirror > p')).toHaveCount(3);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+A');
    await settle(page);
    await openTab(page, 'Home');
}

/** At which side of the page every saved paragraph of text stands: `w:jc`
 *  counts from the side its text starts on. */
async function savedSides(page: Page): Promise<string[]> {
    const xml = readZipEntry(new Uint8Array(await saveFile(page)), 'word/document.xml');
    const paragraphs = xml.match(/<w:p[ >][\s\S]*?<\/w:p>/g) ?? [];
    return paragraphs.map((p) => {
        const rtl = p.includes('<w:bidi/>');
        const jc = /<w:jc w:val="(\w+)"\/>/.exec(p)?.[1] ?? 'left';
        if (jc === 'center' || jc === 'both') return jc;
        const trailing = jc === 'right' || jc === 'end';
        return trailing === rtl ? 'left side' : 'right side';
    });
}

const button = (page: Page, name: string) =>
    page.locator('.nge-align').first().getByRole('button', { name, exact: true });

test('one click puts Arabic and English at the same side of the page (#1200)', async ({ page }) => {
    await openMixed(page);
    const left = button(page, 'Align left');
    const right = button(page, 'Align right');
    const centre = button(page, 'Align center');

    /* They stand at both sides: no button may look pressed. */
    for (const b of [left, centre, right]) {
        await expect(b).toHaveAttribute('aria-pressed', 'false');
    }

    await right.click();
    await expect(right).toHaveAttribute('aria-pressed', 'true');
    await expect(left).toHaveAttribute('aria-pressed', 'false');
    expect(await savedSides(page)).toEqual(['right side', 'right side', 'right side']);

    await left.click();
    await expect(left).toHaveAttribute('aria-pressed', 'true');
    await expect(right).toHaveAttribute('aria-pressed', 'false');
    expect(await savedSides(page)).toEqual(['left side', 'left side', 'left side']);

    /* One undo step each, and the buttons follow. */
    const undo = page.getByRole('button', { name: 'Undo', exact: true });
    await undo.click();
    await expect(right).toHaveAttribute('aria-pressed', 'true');
    await undo.click();
    await expect(right).toHaveAttribute('aria-pressed', 'false');
    await expect(left).toHaveAttribute('aria-pressed', 'false');

    await centre.click();
    await expect(centre).toHaveAttribute('aria-pressed', 'true');
    expect(await savedSides(page)).toEqual(['center', 'center', 'center']);
});
