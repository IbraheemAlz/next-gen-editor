import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, openTab, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { docxPackage, REL, sectPr, XML } from './helpers/picture-docx';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, p } from './helpers/tables';

/* Issue #938 - the palettes show the colours of the document's own theme, and
 * what is picked there refers to it. Issue #795 - so does a style Word knows
 * and the document gets only now. */

const INPUT = 'textarea[data-nge-hidden-input]';
const THEME = {
    dk1: '000000',
    lt1: 'FFFFFF',
    dk2: '44546A',
    lt2: 'E7E6E6',
    accent1: '2A9D8F',
    accent2: 'ED7D31',
    accent3: 'A5A5A5',
    accent4: 'FFC000',
    accent5: '5B9BD5',
    accent6: '70AD47',
};

function themedDocx(): Uint8Array {
    const font = (name: string) =>
        `<a:latin typeface="${name}"/><a:ea typeface=""/><a:cs typeface=""/>`;
    const colours = Object.entries(THEME)
        .map(([slot, hex]) => `<a:${slot}><a:srgbClr val="${hex}"/></a:${slot}>`)
        .join('');
    return docxPackage({
        body: p('first words') + p('second') + sectPr(1440),
        docRels: [['rId1', `${REL}theme`, 'theme/theme1.xml']],
        parts: [
            {
                name: 'word/theme/theme1.xml',
                type: 'application/vnd.openxmlformats-officedocument.theme+xml',
                xml:
                    `${XML}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Own">` +
                    `<a:themeElements><a:clrScheme name="Own">${colours}</a:clrScheme>` +
                    `<a:fontScheme name="Own"><a:majorFont>${font('Georgia')}</a:majorFont>` +
                    `<a:minorFont>${font('Arial')}</a:minorFont></a:fontScheme></a:themeElements></a:theme>`,
            },
        ],
    });
}

async function open(page: Page, docx: Uint8Array, says: string): Promise<void> {
    await openThroughFileMenu(page, Buffer.from(docx));
    await expect.poll(() => documentText(page)).toContain(says);
    await page.keyboard.press('Control+Home');
    await settle(page);
}

const background = (swatch: Locator): Promise<string> =>
    swatch.evaluate((el) => getComputedStyle(el).backgroundColor);

const xml = async (page: Page): Promise<string> =>
    partXml(await saveThroughFileMenu(page), 'word/document.xml');

test('text takes a colour of the theme and the file refers to it', async ({ page }) => {
    await boot(page);
    await open(page, themedDocx(), 'second');
    const word = await caretRectAt(page, block(0), 1);
    const on = await client(page, word.x + 2, word.y + word.h / 2);
    await page.mouse.dblclick(on.x, on.y);

    const button = await ribbonTool(page, 'Home', 'Text colour');
    const palette = page.getByRole('dialog', { name: 'Text colour' });
    await button.click();
    const theme = palette.getByRole('radiogroup', { name: 'Theme Colors' });
    await expect(theme.getByRole('radio')).toHaveCount(60);
    const teal = theme.getByRole('radio', { name: 'Teal, Accent 1', exact: true });
    expect(await background(teal)).toBe('rgb(42, 157, 143)');
    const darker = theme.getByRole('radio', { name: 'Teal, Accent 1, Darker 25%' });
    const shown = await background(darker);
    await darker.click();
    await expect(palette).toHaveCount(0);
    await settle(page);

    const saved = await xml(page);
    expect(saved).toMatch(
        /<w:color w:val="[0-9A-F]{6}" w:themeColor="accent1" w:themeShade="BF"\/><\/w:rPr><w:t[^>]*>first </,
    );
    await button.click();
    await expect(palette.getByRole('radio', { checked: true })).toHaveAccessibleName(
        'Teal, Accent 1, Darker 25%',
    );
    expect(await background(button.locator('.nge-color__bar'))).toBe(shown);
    /* A standard colour is no colour of the theme. */
    await palette.getByRole('radio', { name: 'Red', exact: true }).click();
    await settle(page);
    const red = await xml(page);
    expect(red).toContain('<w:color w:val="FF0000"/>');
    expect(red).not.toContain('themeColor');
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await xml(page)).toBe(saved);
});

test('the keys reach a colour of the palette, and typing goes on in it', async ({ page }) => {
    await boot(page);
    await open(page, themedDocx(), 'second');
    const button = await ribbonTool(page, 'Home', 'Text colour');
    await button.focus();
    await page.keyboard.press('Enter');
    const palette = page.getByRole('dialog', { name: 'Text colour' });
    await expect(palette).toBeVisible();
    /* "Automatic", then one stop for the theme's colours. */
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await expect(
        palette.getByRole('radio', { name: 'White, Background 1', exact: true }),
    ).toBeFocused();
    for (const key of ['ArrowRight', 'ArrowRight', 'ArrowRight', 'ArrowRight', 'ArrowDown']) {
        await page.keyboard.press(key);
    }
    await expect(
        palette.getByRole('radio', { name: 'Teal, Accent 1, Lighter 80%' }),
    ).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(palette).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.type('New ');
    await settle(page);
    expect(await xml(page)).toMatch(/w:themeTint="33"\/><\/w:rPr><w:t[^>]*>New </);
});

test('the page colour, and a document with another theme or none', async ({ page }) => {
    await boot(page);
    await open(page, themedDocx(), 'second');
    await openTab(page, 'Layout');
    const button = page.getByRole('button', { name: 'Page color', exact: true });
    await button.click();
    const menu = page.getByRole('menu', { name: 'Page color' });
    const lighter = menu.getByRole('menuitemradio', { name: 'Teal, Accent 1, Lighter 80%' });
    const shown = await background(lighter);
    await lighter.click();
    await settle(page);
    const paper = async (): Promise<string> => {
        const px: Array<number[] | null> = await page.evaluate(
            (at) => (window as any).__engineClient.probePagePixels(0, [at]),
            { x: 20, y: 20 },
        );
        return `rgb(${px[0]!.slice(0, 3).join(', ')})`;
    };
    await expect.poll(paper).toBe(shown);
    expect(await xml(page)).toMatch(
        /<w:background w:color="[0-9A-F]{6}" w:themeColor="accent1" w:themeTint="33"\/>/,
    );

    /* One without a theme is offered Office's, and keeps the colour itself. */
    await open(page, storedDocx(documentXml(p('plain'))), 'plain');
    await openTab(page, 'Layout');
    await button.click();
    await expect(menu.getByRole('menuitemradio', { name: 'Teal, Accent 1', exact: true })).toHaveCount(0);
    await menu.getByRole('menuitemradio', { name: 'Dark Teal, Accent 1', exact: true }).click();
    await settle(page);
    expect(await xml(page)).toContain('<w:background w:color="156082"/>');
});

test('a heading from the style menu is in the font and the colour of the theme', async ({ page }) => {
    await boot(page);
    await open(page, themedDocx(), 'second');
    await (await ribbonTool(page, 'Home', /^Paragraph style/)).click();
    await page.getByRole('menuitemradio', { name: 'Heading 1', exact: true }).click();
    await settle(page);
    const font = await ribbonTool(page, 'Home', 'Font family', 'combobox');
    await expect(font.locator('option:checked')).toHaveText('Georgia');
    const bar = (await ribbonTool(page, 'Home', 'Text colour')).locator('.nge-color__bar');
    const accent = await background(bar);

    const saved = await saveThroughFileMenu(page);
    const styles = partXml(saved, 'word/styles.xml');
    const heading = /<w:style [^>]*w:styleId="Heading1">.*?<\/w:style>/s.exec(styles)?.[0] ?? '';
    expect(heading).toContain('w:asciiTheme="majorHAnsi"');
    const color = /<w:color w:val="(\w{6})" w:themeColor="accent1" w:themeShade="BF"\/>/.exec(heading);
    const rgb = [0, 2, 4].map((at) => parseInt(color![1]!.slice(at, at + 2), 16));
    expect(accent).toBe(`rgb(${rgb.join(', ')})`);
    /* The text says only which style it is in. */
    expect(partXml(saved, 'word/document.xml')).toContain(
        '<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t',
    );
});
