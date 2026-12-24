import { expect, test, type Page } from '@playwright/test';
import { blank, keys, open, type, xmlOf } from './helpers/arabic';
import { documentXml, protectionSettingsXml, storedDocx } from './helpers/docx';
import { boot, documentText, ribbonTool } from './helpers/editor';
import { expectNoMessage, toast } from './helpers/messages';
import { p } from './helpers/tables';

/* Issue #1380 - Ctrl+Alt+F and Ctrl+Alt+D, Word's keys for a footnote and an
 * endnote. Without them what one types next stands in the text. Real keys only;
 * AltGr on the same keys: `altgr-typing.spec.ts`. */

const FOOTNOTE = 'Control+Alt+f';
const ENDNOTE = 'Control+Alt+d';

const notes = (page: Page) =>
    page.locator('.a11y-mirror').locator('[role="doc-footnote"], [role="doc-endnotes"] li');

for (const [kind, key, label] of [
    ['footnote', FOOTNOTE, 'Ctrl+Alt+F'],
    ['endnote', ENDNOTE, 'Ctrl+Alt+D'],
] as const) {
    test(`${label} makes the ${kind} one types next, and Ctrl+Z goes back step by step`, async ({
        page,
    }) => {
        await blank(page);
        await type(page, 'Sales rose');
        await keys(page, key);
        await type(page, 'Annual report');
        await expect(notes(page)).toHaveCount(1);
        await expect(notes(page)).toContainText('Annual report');
        const text = await xmlOf(page);
        expect(text).toMatch(new RegExp(`Sales rose.*<w:${kind}Reference `, 's'));
        expect(text).not.toContain('Annual');
        await expectNoMessage(toast(page));

        /* First the words, then the note. */
        await keys(page, 'Control+z');
        await expect(notes(page)).toHaveCount(1);
        await expect(notes(page)).not.toContainText('Annual');
        await keys(page, 'Control+z');
        await expect(notes(page)).toHaveCount(0);
        await type(page, '!');
        expect(await documentText(page)).toBe('Sales rose!');

        const button = await ribbonTool(page, 'References', `Insert ${kind}`);
        expect(await button.getAttribute('title')).toContain(`(${label})`);
    });
}

test('where a note cannot stand, the key says why and changes nothing', async ({ page }) => {
    /** `key` where the caret is: told `why`, and the text is what it was. */
    const refused = async (key: string, why: string): Promise<void> => {
        const before = await xmlOf(page);
        const there = await notes(page).count();
        await keys(page, key);
        await expect(toast(page)).toContainText(why);
        expect(await xmlOf(page)).toBe(before);
        await expect(notes(page)).toHaveCount(there);
    };

    await boot(page);
    const locked =
        '<w:sdt><w:sdtPr><w:id w:val="1"/><w:lock w:val="contentLocked"/></w:sdtPr>' +
        `<w:sdtContent>${p('Fixed words')}</w:sdtContent></w:sdt>`;
    await open(page, storedDocx(documentXml(locked + p('Free words'))));
    await keys(page, 'Control+Home', 'ArrowRight');
    await refused(ENDNOTE, 'The content of this control is locked');

    /* Below it one goes in. A note holds no note. */
    await keys(page, 'Control+End', FOOTNOTE);
    await expect(notes(page)).toHaveCount(1);
    await refused(FOOTNOTE, 'not available while editing a note');

    const protection = protectionSettingsXml('readOnly');
    await open(page, storedDocx(documentXml(p('Sales rose')), undefined, protection));
    await refused(FOOTNOTE, 'This document is protected (read-only)');
});
