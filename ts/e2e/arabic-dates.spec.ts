import { expect, test, type Page } from '@playwright/test';
import { boot, documentText, openTab, setClock, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client } from './helpers/tables';

/* Issues #827 / #828 — the dates of an Arabic document: Insert > Field offers
 * a Gregorian and a Hijri date in a right-to-left paragraph, F9 and a save
 * bring them up to date, an opened file shows them again; and the calendar of
 * a date control counts by the civil calendar of Saudi Arabia. */

const INPUT = 'textarea[data-nge-hidden-input]';

async function emptyPage(page: Page): Promise<void> {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Delete');
}

/** The dates the Field menu offers. */
async function openFieldMenu(page: Page): Promise<string[]> {
    await openTab(page, 'Insert');
    await page.getByRole('button', { name: /^Field$/ }).click();
    const dates = page.getByRole('menuitem', { name: /^Date/ });
    await expect(dates.first()).toBeVisible();
    return dates.allInnerTexts();
}

async function insertDate(page: Page, name: string): Promise<void> {
    await openFieldMenu(page);
    await page.getByRole('menuitem', { name, exact: true }).click();
    await expect(page.locator(INPUT)).toBeFocused();
}

test('a right-to-left paragraph takes a Gregorian and a Hijri date', async ({ page }) => {
    test.setTimeout(90_000);
    await setClock(page, [2026, 12, 24]);
    await emptyPage(page);
    /* Left to right: the one date there was. */
    expect(await openFieldMenu(page)).toEqual(['Date']);
    await page.keyboard.press('Escape');

    await page.locator(INPUT).focus();
    await page.keyboard.type('التاريخ ');
    await settle(page);
    expect(await openFieldMenu(page)).toEqual(['Date, Gregorian', 'Date, Hijri']);
    await page.keyboard.press('Escape');
    await insertDate(page, 'Date, Hijri');
    await page.keyboard.type(' الموافق ');
    /* The menu sends the caret it has been told (issue #964). */
    await settle(page);
    await insertDate(page, 'Date, Gregorian');
    await expect
        .poll(() => documentText(page))
        .toBe('التاريخ 15 رجب 1448 الموافق 24 ديسمبر 2026');

    /* The next day, F9. */
    await setClock(page, [2026, 12, 25]);
    await page.locator(INPUT).focus();
    await page.keyboard.press('F9');
    const friday = 'التاريخ 16 رجب 1448 الموافق 25 ديسمبر 2026';
    await expect.poll(() => documentText(page)).toBe(friday);

    /* A save writes the day it is saved on, opening shows it as saved. */
    await setClock(page, [2026, 12, 26]);
    const saved = await saveThroughFileMenu(page);
    const xml = partXml(saved, 'word/document.xml');
    expect(xml).toContain('DATE \\u \\@ "d MMMM yyyy"');
    expect(xml).toContain('DATE \\@ "d MMMM yyyy"');
    await openThroughFileMenu(page, saved);
    await expect
        .poll(() => documentText(page), { timeout: 15_000 })
        .toBe(friday.replace('16', '17').replace('25', '26'));
    await expect(page.locator('.a11y-mirror p').first()).toHaveAttribute('dir', 'rtl');
});

test('a date control shows the month of the Umm al-Qura calendar', async ({ page }) => {
    await boot(page);
    const body =
        '<w:p><w:pPr><w:bidi/></w:pPr><w:sdt><w:sdtPr><w:alias w:val="اليوم"/><w:id w:val="7"/>' +
        '<w:date w:fullDate="2025-03-01T00:00:00Z"><w:dateFormat w:val="d MMMM yyyy"/>' +
        '<w:lid w:val="ar-SA"/><w:storeMappedDataAs w:val="dateTime"/><w:calendar w:val="umalqura"/>' +
        '</w:date></w:sdtPr><w:sdtContent><w:r><w:rPr><w:rtl/></w:rPr><w:t>1 رمضان 1446</w:t></w:r>' +
        '</w:sdtContent></w:sdt></w:p><w:p><w:r><w:t>after</w:t></w:r></w:p>';
    await openThroughFileMenu(page, Buffer.from(storedDocx(documentXml(body))));
    const line = page.locator('.a11y-mirror p').first();
    await expect(line).toHaveText('1 رمضان 1446', { timeout: 15_000 });

    const inside = await caretRectAt(page, block(0), 6);
    const at = await client(page, inside.x, inside.y + inside.h / 2);
    await caretRectAt(page, block(1), 0);
    await page.mouse.click(at.x, at.y);
    await settle(page);
    await page.keyboard.press('Alt+ArrowDown');
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText(/رمضان\s*١٤٤٦/);
    /* The first of Ramadan, a Saturday; the last is the 29th. */
    await expect(page.locator(':focus')).toHaveAccessibleName(/السبت.*١ .*رمضان.*١٤٤٦/);
    await page.keyboard.press('ArrowRight');
    await expect(page.locator(':focus')).toHaveAccessibleName(/الجمعة.*٢٩ .*شعبان.*١٤٤٦/);
    for (let i = 0; i < 29; i += 1) await page.keyboard.press('ArrowLeft');
    await expect(page.locator(':focus')).toHaveAccessibleName(/السبت.*٢٩ .*رمضان.*١٤٤٦/);
    await page.keyboard.press('Enter');
    await expect(line).toHaveText('29 رمضان 1446');
    const saved = await saveThroughFileMenu(page);
    expect(partXml(saved, 'word/document.xml')).toContain('w:fullDate="2025-03-29T00:00:00Z"');
});
