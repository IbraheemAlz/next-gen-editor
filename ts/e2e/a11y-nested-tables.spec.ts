/* Issue #198 — a table in a cell and the rows that head a table, in the screen
 * reader's copy, as Chrome hands them on. Which rows, cells and patches is
 * proven in `a11y_nested_table_tests.rs`. */
import { expect, test } from '@playwright/test';
import { answered, boot } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { openDocx, p, tbl } from './helpers/tables';

test('a table in a cell is read there, and heading cells name their columns', async ({ page }) => {
    await boot(page);
    const inner = tbl([1500, 1500], [[p('Green'), p('Black')]]);
    const outer = tbl(
        [3000, 4000],
        [
            [p('Drink'), p('Kinds')],
            [p('Tea'), p('Two of them:') + inner + p('')],
        ],
    ).replace('<w:tr>', '<w:tr><w:trPr><w:tblHeader/></w:trPr>');
    await openDocx(page, 'nested.docx', storedDocx(documentXml(outer + p('End'))));
    const mirror = page.locator('.a11y-mirror');
    await expect(mirror).toContainText('End');

    const host = mirror.getByRole('table').first();
    await expect(host.getByRole('columnheader')).toHaveText(['Drink', 'Kinds']);
    const nested = host.getByRole('gridcell').getByRole('table');
    await expect(nested.getByRole('gridcell')).toHaveText(['Green', 'Black']);
    await expect(nested.getByRole('columnheader')).toHaveCount(0);

    /* A letter in it, and what the arrows meet is where the copy says. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    for (const key of ['Control+Home', 'Tab', 'ArrowDown', 'ArrowDown', 'Home']) {
        await page.keyboard.press(key);
    }
    await page.keyboard.type('very ');
    await answered(page);
    await expect(nested.getByRole('gridcell')).toHaveText(['very Green', 'Black']);
    await expect(host.getByRole('columnheader')).toHaveText(['Drink', 'Kinds']);
});
