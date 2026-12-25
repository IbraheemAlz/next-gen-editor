/* Issue #892 — a link is a link in the screen-reader mirror: found by its
 * role, with the address it leads to, and followed when it is activated. */
import { test, expect } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { openDocx } from './helpers/tables';

const run = (t: string, props = ''): string =>
    `<w:r>${props && `<w:rPr>${props}</w:rPr>`}<w:t xml:space="preserve">${t}</w:t></w:r>`;
const link = (code: string, text: string): string =>
    `<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK ${code} </w:instrText></w:r>` +
    `<w:r><w:fldChar w:fldCharType="separate"/></w:r>${text}<w:r><w:fldChar w:fldCharType="end"/></w:r>`;
const BODY =
    `<w:p>${run('See ')}${link('"https://example.com/a" \\o "All about it"', run('the ') + run('manual', '<w:b/>'))}` +
    `${run(' or ')}<w:hyperlink w:anchor="Budget" w:tooltip="Our money">${run('the budget')}</w:hyperlink>` +
    `${run(' or ')}<w:hyperlink w:anchor="Budget">${run('page 2')}</w:hyperlink>${run('.')}</w:p>` +
    `<w:p>${run('text')}</w:p>` +
    `<w:p><w:bookmarkStart w:id="1" w:name="Budget"/>${run('Money')}<w:bookmarkEnd w:id="1"/></w:p>`;

test('a screen reader finds the links, hears their tips and where they lead, and can follow them', async ({
    page,
}) => {
    await page.addInitScript(() => {
        const opened: string[] = [];
        Object.assign(window, { opened });
        window.open = (url) => {
            opened.push(String(url));
            return null;
        };
    });
    await boot(page);
    await openDocx(page, 'links.docx', storedDocx(documentXml(BODY)));
    await expect.poll(() => documentText(page)).toContain('See the manual or the budget or page 2.');

    const mirror = page.locator('.a11y-mirror');
    await expect(mirror.getByRole('link')).toHaveCount(3);
    const manual = mirror.getByRole('link', { name: 'the manual', exact: true });
    await expect(manual).toHaveAttribute('href', 'https://example.com/a');
    /* The document's own tip: on the page it stands in the card of a click. */
    await expect(manual).toHaveAccessibleDescription('All about it');
    const budget = mirror.getByRole('link', { name: 'the budget' });
    const place = 'Leads to the place Budget in this document';
    await expect(budget).toHaveAccessibleDescription(`Our money. ${place}`);
    await expect(mirror.getByRole('link', { name: 'page 2' })).toHaveAccessibleDescription(place);

    /* A screen reader activates with a click event on the element. */
    await manual.dispatchEvent('click');
    expect(await page.evaluate(() => (window as unknown as { opened: string[] }).opened)).toEqual([
        'https://example.com/a',
    ]);
    await expect(page).toHaveURL(/\/$/);
    await budget.dispatchEvent('click');
    await settle(page);
    await page.keyboard.type('More ');
    await expect.poll(() => documentText(page)).toContain('\nMore Money');

    /* What is typed beside a link is no part of it. */
    await expect(mirror.getByRole('link')).toHaveCount(3);
});
