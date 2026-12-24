import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { savedXml } from './helpers/clipboard';
import { packageMarkers, savedMarkers, shownMarkers } from './helpers/lists';
import { NS, REL, XML, docxPackage, sectPr } from './helpers/picture-docx';
import { openThroughFileMenu } from './helpers/review';

/* Issue #1250 — Word's own templates make "List Bullet" with a list of ONE
 * level. Tab in front of such an item used to put it on a level the list does
 * not have: the bullet was gone, and Shift+Tab was the only way back.
 *
 * Now it goes on to the next style of the family ("List Bullet 2") where the
 * document has it, else it stands one step further in. Real keys; the file
 * that is saved is read as Word reads it. */

const INPUT = 'textarea[data-nge-hidden-input]';
const NUMBERING = [`${REL}numbering`, 'numbering.xml'] as const;
const STYLES = [`${REL}styles`, 'styles.xml'] as const;

/** `apple` and `pear` in "List Bullet"; the first `styles` of its family. */
function template(styles: number): Uint8Array {
    const place = (i: number): string => (i === 0 ? '' : String(i + 1));
    const each = (make: (i: number) => string): string =>
        Array.from({ length: styles }, (_, i) => make(i)).join('');
    const abstract = (i: number): string =>
        `<w:abstractNum w:abstractNumId="${i}"><w:multiLevelType w:val="singleLevel"/>` +
        `<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/>` +
        `<w:pStyle w:val="ListBullet${place(i)}"/><w:lvlText w:val="\u2022"/><w:lvlJc w:val="left"/>` +
        `<w:pPr><w:ind w:left="${432 * (i + 1)}" w:hanging="432"/></w:pPr></w:lvl></w:abstractNum>`;
    const num = (i: number): string =>
        `<w:num w:numId="${51 + i}"><w:abstractNumId w:val="${i}"/></w:num>`;
    const style = (i: number): string =>
        `<w:style w:type="paragraph" w:styleId="ListBullet${place(i)}">` +
        `<w:name w:val="List Bullet${i === 0 ? '' : ` ${i + 1}`}"/><w:basedOn w:val="Normal"/>` +
        `<w:pPr><w:numPr><w:numId w:val="${51 + i}"/></w:numPr></w:pPr></w:style>`;
    const item = (text: string): string =>
        `<w:p><w:pPr><w:pStyle w:val="ListBullet"/></w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;
    return docxPackage({
        body: item('apple') + item('pear') + sectPr(1440),
        docRels: [
            ['rId1', ...NUMBERING],
            ['rId2', ...STYLES],
        ],
        numbering: `${XML}<w:numbering ${NS}>${each(abstract)}${each(num)}</w:numbering>`,
        styles:
            `${XML}<w:styles ${NS}><w:style w:type="paragraph" w:default="1" w:styleId="Normal">` +
            `<w:name w:val="Normal"/></w:style>${each(style)}</w:styles>`,
    });
}

/** The second paragraph of the file as it would be saved now. */
async function pear(page: Page): Promise<string> {
    return (await savedXml(page)).split('<w:p>').at(-1)!;
}

async function bulletsStay(page: Page): Promise<void> {
    const both = [
        { text: 'apple', marker: '\u2022' },
        { text: 'pear', marker: '\u2022' },
    ];
    expect(await savedMarkers(page)).toEqual(both);
    await expect.poll(() => shownMarkers(page)).toEqual(both);
}

const left = (page: Page): Promise<number> =>
    page.locator('.caret').evaluate((el) => parseFloat(el.style.left));

for (const styles of [3, 1]) {
    test(`Tab in a list of one level, ${styles} styles in the family`, async ({ page }) => {
        const file = template(styles);
        expect(packageMarkers(file).map((l) => l.marker)).toEqual(['\u2022', '\u2022']);
        await boot(page);
        await openThroughFileMenu(page, file);
        await page.locator(INPUT).focus();
        await page.keyboard.press('Control+End');
        await page.keyboard.press('Home');
        await settle(page);
        const before = await left(page);
        const was = await pear(page);
        expect(was).toContain('<w:pStyle w:val="ListBullet"/>');

        await page.keyboard.press('Tab');
        await settle(page);
        await bulletsStay(page);
        expect(await left(page)).toBeGreaterThan(before + 10);
        const once = await pear(page);
        if (styles > 1) expect(once).toContain('<w:pStyle w:val="ListBullet2"/>');
        else expect(once).toContain('w:left="720"');

        await page.keyboard.press('Tab');
        await settle(page);
        await bulletsStay(page);
        await page.keyboard.press('Shift+Tab');
        await page.keyboard.press('Shift+Tab');
        await settle(page);
        await bulletsStay(page);
        expect(await left(page)).toBeCloseTo(before, 0);
        expect(await pear(page)).toContain('<w:pStyle w:val="ListBullet"/>');
    });
}
