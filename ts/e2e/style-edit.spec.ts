import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, expect, type Locator, type Page } from '@playwright/test';
import { cairoComesLater } from './helpers/cairo';
import { documentState, watchDocument } from './helpers/dialogs';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { boot, settle, styleTool } from './helpers/editor';
import { pixels } from './helpers/images';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt } from './helpers/tables';

/* "Edit style" on a German document with a header, a footnote and a text box:
 * the page follows at once wherever the style is used (#966), a style can
 * space and hide its text (#917), and the row of a heading names its key
 * whatever the heading's id is (#844). The dialog shows what the style has, and
 * writes what was changed alone (#1348). A style gets another base, another name
 * and another follower there, and one of one's own can go (#1300). */

const GERMAN = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/lists_and_headings.docx', import.meta.url),
    ),
);
const mirror = (page: Page): Locator => page.locator('.a11y-mirror');
const HEADING = 'Safety rules (draft)';

test.beforeEach(async ({ page }) => {
    await boot(page);
    await openThroughFileMenu(page, GERMAN);
    await expect(mirror(page)).toContainText('Note item');
});

/** The row of colours with this name. */
const colors = (dialog: Locator, row: string): Locator => dialog.getByRole('group', { name: row });

/** "Edit style <name>", `change` made, applied. */
async function editStyle(
    page: Page,
    name: string,
    change: (dialog: Locator) => Promise<void>,
): Promise<void> {
    await (await styleTool(page, name, 'Edit style…')).click();
    const dialog = page.getByRole('dialog', { name: /Edit style/ });
    await change(dialog);
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
}

/* Where the stories stand on the A4 page (CSS px; the page has no other ink
 * there): the header, the body, the text box at its right, the two lines of
 * the footnote. */
const PLACES: Record<string, [x: number, y: number, w: number, h: number]> = {
    header: [96, 48, 200, 40],
    body: [96, 100, 200, 250],
    'text box': [440, 100, 200, 800],
    footnote: [96, 994, 200, 33],
};

/** Which colours the text of each place has. Every third row of pixels cuts
 * each letter at least twice. */
async function inks(page: Page): Promise<Record<string, string[]>> {
    return page.evaluate(async (places) => {
        const dpr = window.devicePixelRatio;
        const out: Record<string, string[]> = {};
        for (const [name, [x, y, w, h]] of Object.entries(places)) {
            const points = [];
            for (let row = 0; row < h!; row += 3) {
                for (let i = 0; i < w!; i += 1) {
                    points.push({ x: (x! + i) * dpr, y: (y! + row) * dpr });
                }
            }
            const seen = new Set<string>();
            for (const px of await (window as any).__engineClient.probePagePixels(0, points)) {
                const [r, g, b, a] = px as number[];
                if (a! < 200 || g! > 60 || b! > 60) continue;
                if (r! < 60) seen.add('black');
                if (r! > 200) seen.add('red');
            }
            out[name] = [...seen].sort();
        }
        return out;
    }, PLACES);
}

const all = (colour: string): Record<string, string[]> =>
    Object.fromEntries(Object.keys(PLACES).map((place) => [place, [colour]]));

test('the header, the footnote and the text box follow an edited style at once', async ({
    page,
}) => {
    expect(await inks(page)).toEqual(all('black'));
    await editStyle(page, 'Normal', (dialog) =>
        colors(dialog, 'Text colour').getByRole('button', { name: '#ff0000' }).click(),
    );
    expect(await inks(page)).toEqual(all('red'));
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await inks(page)).toEqual(all('black'));
});

test('a style expands its text, on the page and in the file', async ({ page }) => {
    const width = async (): Promise<number> => {
        const at = (offset: number) => caretRectAt(page, block(0), offset);
        const [from, to] = [await at(0), await at(HEADING.length)];
        return (to.x - from.x) / (await page.evaluate(() => window.devicePixelRatio));
    };
    const before = await width();
    await editStyle(page, 'Heading 1', async (dialog) => {
        const spacing = dialog.getByLabel('Spacing', { exact: true });
        await expect(spacing.locator('option:checked')).toHaveText('Normal');
        await spacing.selectOption({ label: 'Expanded' });
        await expect(dialog.getByLabel('Spacing: by (pt)')).toHaveValue('1');
    });
    /* One point behind each letter. */
    expect(Math.round(((await width()) - before) * 0.75)).toBe(HEADING.length);

    const saved = await saveThroughFileMenu(page);
    expect(partXml(saved, 'word/styles.xml')).toMatch(
        /w:styleId="berschrift1".*?<w:spacing w:val="20"\/>.*?<\/w:style>/,
    );
    await openThroughFileMenu(page, saved);
    await expect(mirror(page)).toContainText('Note item');
    expect(Math.round(((await width()) - before) * 0.75)).toBe(HEADING.length);
});

test('a style hides its text and shows it again', async ({ page }) => {
    const hide = (on: boolean) =>
        editStyle(page, 'Kapitel', async (dialog) => {
            const box = dialog.getByRole('checkbox', { name: 'Hidden' });
            expect(await box.evaluate((el: HTMLInputElement) => el.indeterminate)).toBe(false);
            await expect(box).toBeChecked({ checked: !on });
            await box.setChecked(on);
        });
    await expect(mirror(page)).toContainText('Maintenance');
    await hide(true);
    await expect(mirror(page)).not.toContainText('Maintenance');
    const saved = await saveThroughFileMenu(page);
    expect(partXml(saved, 'word/styles.xml')).toMatch(
        /w:styleId="Kapitel".*?<w:vanish\/>.*?<\/w:style>/,
    );
    await openThroughFileMenu(page, saved);
    await expect(mirror(page)).toContainText('Note item');
    await expect(mirror(page)).not.toContainText('Maintenance');
    await hide(false);
    await expect(mirror(page)).toContainText('Maintenance');
});

test('the heading of a German document names its key, and the key applies it', async ({
    page,
}) => {
    await caretRectAt(page, block(1), 3);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Alt+Digit1');
    await settle(page);
    const trigger = page.locator('.nge-styles__trigger');
    await expect(trigger).toContainText('Heading 1');
    await trigger.click();
    const row = (id: string): Locator => page.locator(`.nge-styles__item[data-nge-style="${id}"]`);
    await expect(row('berschrift1')).toHaveAttribute('aria-checked', 'true');
    await expect(row('berschrift1')).toHaveAttribute('aria-keyshortcuts', 'Control+Alt+1');
    await expect(row('berschrift1')).toContainText('Ctrl+Alt+1');
    await expect(row('Standard')).toHaveAttribute('aria-keyshortcuts', 'Control+Alt+0');
    await expect(row('Heading2')).toHaveAttribute('aria-keyshortcuts', 'Control+Alt+2');
    expect(await row('Kapitel').getAttribute('aria-keyshortcuts')).toBeNull();
});

/* "Chapter" says italics alone: the rest it has from "Heading 1". "Key word"
 * says bold and leaves all else to its paragraph. */
const OWN = stylesXml(
    '<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Arial"/><w:sz w:val="22"/><w:szCs w:val="24"/></w:rPr></w:rPrDefault></w:docDefaults>' +
        '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="80" w:line="360" w:lineRule="auto"/><w:ind w:left="720" w:hanging="360"/><w:jc w:val="center"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:color w:val="2F5496" w:themeColor="accent1"/><w:spacing w:val="30"/><w:sz w:val="32"/><w:szCs w:val="36"/></w:rPr></w:style>' +
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Chapter"><w:name w:val="Chapter"/><w:basedOn w:val="Heading1"/><w:qFormat/><w:rPr><w:i/><w:iCs/></w:rPr></w:style>' +
        '<w:style w:type="character" w:customStyle="1" w:styleId="Keyword"><w:name w:val="Key word"/><w:qFormat/><w:rPr><w:b/><w:bCs/></w:rPr></w:style>',
);
const BOOK = storedDocx(
    documentXml(
        '<w:p><w:pPr><w:pStyle w:val="Chapter"/></w:pPr><w:r><w:t>The first chapter</w:t></w:r></w:p>' +
            '<w:p><w:r><w:rPr><w:rStyle w:val="Keyword"/></w:rPr><w:t>Water</w:t></w:r></w:p>',
    ),
    OWN,
);

test('the dialog shows what a style has, and OK without a change writes nothing', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await openThroughFileMenu(page, BOOK);
    await expect(mirror(page)).toContainText('The first chapter');
    await watchDocument(page);
    const start = await documentState(page);
    const dialog = page.getByRole('dialog', { name: /Edit style/ });
    const field = (slot: string, name: string): Locator =>
        dialog.locator(`[data-nge-font-slot="${slot}"][data-nge-field="${name}"]`);
    const box = (label: string): Locator => dialog.getByLabel(label, { exact: true });
    const chosen = (label: string): Locator => box(label).locator('option:checked');

    await (await styleTool(page, 'Chapter', 'Edit style…')).click();
    await expect(box('Display name')).toHaveValue('Chapter');
    await expect(field('Latin', 'size')).toHaveValue('16');
    await expect(field('ComplexScript', 'size')).toHaveValue('18');
    await expect(field('Latin', 'italic')).toBeChecked();
    await expect(field('Latin', 'bold')).not.toBeChecked();
    const pressed = (row: string): Locator =>
        colors(dialog, row).locator('button[aria-pressed="true"]');
    await expect(pressed('Text colour')).toHaveAttribute('aria-label', '#2f5496');
    await expect(pressed('Highlight colour')).toHaveText('No colour');
    await expect(chosen('Underline')).toHaveText('None');
    await expect(chosen('Spacing')).toHaveText('Expanded');
    await expect(box('Spacing: by (pt)')).toHaveValue('1.5');
    await expect(chosen('Alignment')).toHaveText('Centered');
    await expect(chosen('Outline level')).toHaveText('Level 1');
    await expect(box('Before')).toHaveValue('12');
    await expect(box('After')).toHaveValue('4');
    await expect(chosen('Line spacing')).toHaveText('1.5 lines');
    await expect(chosen('Special')).toHaveText('Hanging');
    await expect(box('Keep with next')).toBeChecked();
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);

    await (await styleTool(page, 'Key word', 'Edit style…')).click();
    await expect(field('Latin', 'bold')).toBeChecked();
    await expect(field('Latin', 'size')).toHaveValue('');
    await expect(chosen('Spacing')).toHaveText('As in the paragraph');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);

    expect(await documentState(page)).toEqual(start);
    expect(partXml(await saveThroughFileMenu(page), 'word/styles.xml')).toBe(OWN);

    /* One change is one line of the style; the rest stays its base's. */
    await (await styleTool(page, 'Chapter', 'Edit style…')).click();
    await box('After').fill('10');
    await field('ComplexScript', 'size').fill('20');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    expect((await documentState(page)).undoSteps).toBe(start.undoSteps + 1);
    const styles = partXml(await saveThroughFileMenu(page), 'word/styles.xml');
    const chapter = /<w:style [^>]*w:styleId="Chapter".*?<\/w:style>/s.exec(styles)?.[0] ?? '';
    expect(chapter).toContain(
        '<w:pPr><w:spacing w:after="200"/></w:pPr><w:rPr><w:i/><w:iCs/><w:szCs w:val="40"/></w:rPr>',
    );
    expect(styles.replace(chapter, '')).toBe(
        OWN.replace(/<w:style [^>]*w:styleId="Chapter".*?<\/w:style>/s, ''),
    );
});

test('a style gets another base, name and follower, and goes again', async ({ page }) => {
    test.setTimeout(90_000);
    await openThroughFileMenu(page, BOOK);
    await expect(mirror(page)).toContainText('The first chapter');
    await watchDocument(page);
    const start = await documentState(page);
    const dialog = page.getByRole('dialog', { name: /Edit style/ });
    const box = (label: string): Locator => dialog.getByLabel(label, { exact: true });
    const chosen = (label: string): Locator => box(label).locator('option:checked');
    const apply = dialog.getByRole('button', { name: 'Apply' });

    /* What is based on a style, or is that style, cannot be its base. */
    await (await styleTool(page, 'Heading 1', 'Edit style…')).click();
    await expect(chosen('Based on')).toHaveText('Normal');
    const bases = await box('Based on').locator('option').allTextContents();
    expect(bases).toEqual(expect.arrayContaining(['(no style)', 'Normal', 'Title']));
    expect(bases.filter((name) => ['Heading 1', 'Chapter'].includes(name))).toEqual([]);
    /* Its name is what makes it a heading for Word (issue #1400). */
    await expect(box('Display name')).toBeDisabled();
    await expect(box('Display name')).toHaveAccessibleDescription(/keeps its name/);
    await dialog.getByRole('button', { name: 'Cancel' }).click();

    await (await styleTool(page, 'Chapter', 'Edit style…')).click();
    await expect(chosen('Based on')).toHaveText('Heading 1');
    await expect(chosen('Next paragraph')).toHaveText('Chapter');
    await box('Display name').fill('heading 1');
    await apply.click();
    await expect(dialog.getByRole('alert')).toContainText('There is a style with this name');
    expect(await documentState(page)).toEqual(start);
    await box('Display name').fill('Part');
    await box('Based on').selectOption({ label: 'Title' });
    await box('Next paragraph').selectOption({ label: 'Normal' });
    await apply.click();
    await expect(dialog).toHaveCount(0);
    const styles = async (): Promise<string> =>
        partXml(await saveThroughFileMenu(page), 'word/styles.xml');
    expect(await styles()).toContain(
        '<w:name w:val="Part"/><w:basedOn w:val="Title"/><w:next w:val="Normal"/>',
    );
    await expect(page.locator('.nge-styles__trigger')).toContainText('Part');

    /* Its text falls back to the style beneath, and Undo brings it back. */
    await (await styleTool(page, 'Part', 'Delete Part')).click();
    await expect(page.locator('.nge-styles__trigger')).toContainText('Title');
    const saved = await saveThroughFileMenu(page);
    for (const part of ['word/styles.xml', 'word/document.xml']) {
        expect(partXml(saved, part)).not.toContain('"Chapter"');
    }
    expect((await documentState(page)).undoSteps).toBe(start.undoSteps + 2);
    await page.keyboard.press('Control+z');
    await expect(page.locator('.nge-styles__trigger')).toContainText('Part');
    expect(await styles()).toContain('w:styleId="Chapter"');

    /* Word's own styles stay in every document. */
    await styleTool(page, 'Heading 1', 'Edit style…');
    await expect(page.getByRole('menuitem', { name: 'Delete Heading 1' })).toHaveCount(0);
});

/* Issue #1375 - "Shout" is a style on another one, which has the lines, the
 * capitals and the colour. */
test('a style shows and takes lines, capitals, height and a colour behind', async ({ page }) => {
    test.setTimeout(90_000);
    const styles =
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Loud"><w:name w:val="Loud"/><w:qFormat/><w:rPr><w:caps/><w:strike/><w:highlight w:val="yellow"/><w:u w:val="double"/></w:rPr></w:style>' +
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Shout"><w:name w:val="Shout"/><w:basedOn w:val="Loud"/><w:qFormat/></w:style>' +
        '<w:style w:type="character" w:customStyle="1" w:styleId="Soft"><w:name w:val="Soft"/><w:qFormat/></w:style>';
    const file = stylesXml(styles);
    await openThroughFileMenu(
        page,
        storedDocx(
            documentXml(
                '<w:p><w:pPr><w:pStyle w:val="Shout"/></w:pPr><w:r><w:t>Loud text</w:t></w:r></w:p>',
            ),
            file,
        ),
    );
    await expect(mirror(page)).toContainText('Loud text');
    await watchDocument(page);
    const start = await documentState(page);
    const dialog = page.getByRole('dialog', { name: /Edit style/ });
    const tick = (name: string): Locator => dialog.getByRole('checkbox', { name, exact: true });
    const line = dialog.getByLabel('Underline', { exact: true });
    const behind = colors(dialog, 'Highlight colour');
    const apply = dialog.getByRole('button', { name: 'Apply' });
    const undecided = (name: string): Promise<boolean> =>
        tick(name).evaluate((el: HTMLInputElement) => el.indeterminate);

    await (await styleTool(page, 'Shout', 'Edit style…')).click();
    await expect(line).toHaveValue('Double');
    await expect(tick('Strikethrough')).toBeChecked();
    await expect(tick('All caps')).toBeChecked();
    await expect(tick('Small caps')).not.toBeChecked();
    expect(await undecided('Superscript')).toBe(false);
    await expect(behind.locator('button[aria-pressed="true"]')).toHaveAttribute(
        'aria-label',
        '#ffff00',
    );
    await apply.click();
    await expect(dialog).toHaveCount(0);
    await (await styleTool(page, 'Soft', 'Edit style…')).click();
    await expect(line.locator('option:checked')).toHaveText('As in the paragraph');
    for (const name of ['Strikethrough', 'All caps', 'Subscript']) {
        expect(await undecided(name)).toBe(true);
    }
    await expect(behind.locator('button[aria-pressed="true"]')).toHaveCount(0);
    await apply.click();
    await expect(dialog).toHaveCount(0);
    expect(await documentState(page)).toEqual(start);
    expect(partXml(await saveThroughFileMenu(page), 'word/styles.xml')).toBe(file);

    /* One of the two kinds of capitals, one height; all in one step. */
    await editStyle(page, 'Shout', async () => {
        await tick('Small caps').check();
        await expect(tick('All caps')).not.toBeChecked();
        await tick('Subscript').check();
        await tick('Superscript').check();
        await expect(tick('Subscript')).not.toBeChecked();
        await tick('Strikethrough').uncheck();
        await line.selectOption({ label: 'None' });
        await behind.getByRole('button', { name: 'No colour' }).click();
    });
    expect((await documentState(page)).undoSteps).toBe(start.undoSteps + 1);
    const saved = partXml(await saveThroughFileMenu(page), 'word/styles.xml');
    const shout = /<w:style [^>]*w:styleId="Shout".*?<\/w:style>/s.exec(saved)?.[0] ?? '';
    for (const part of [
        '<w:caps w:val="0"/>',
        '<w:smallCaps/>',
        '<w:strike w:val="0"/>',
        '<w:u w:val="none"/>',
        '<w:highlight w:val="none"/>',
        '<w:vertAlign w:val="superscript"/>',
    ]) {
        expect(shout).toContain(part);
    }
    await (await styleTool(page, 'Shout', 'Edit style…')).click();
    await expect(tick('Superscript')).toBeChecked();
    await expect(tick('Small caps')).toBeChecked();
    await expect(line).toHaveValue('None');
    await expect(behind.getByRole('button', { name: 'No colour' })).toHaveAttribute(
        'aria-pressed',
        'true',
    );
});

/* Issue #1375 - "Entry" is a style on "List", which has a centred stop and one
 * with dots. */
test('a style shows and takes tab stops', async ({ page }) => {
    /* Three times the limit of the run, a longer one of a busy machine too. */
    test.slow();
    const styles =
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="List"><w:name w:val="Lines"/><w:qFormat/><w:pPr><w:tabs><w:tab w:val="center" w:pos="2880"/><w:tab w:val="right" w:leader="dot" w:pos="7200"/></w:tabs></w:pPr></w:style>' +
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Entry"><w:name w:val="Entry"/><w:basedOn w:val="List"/><w:qFormat/></w:style>';
    const body =
        '<w:p><w:pPr><w:pStyle w:val="Entry"/></w:pPr><w:r><w:t>A</w:t><w:tab/><w:t>B</w:t></w:r></w:p>';
    await openThroughFileMenu(page, storedDocx(documentXml(body), stylesXml(styles)));
    await expect(mirror(page)).toContainText('A');
    await watchDocument(page);
    const dialog = page.getByRole('dialog', { name: /Edit style/ });
    const at = (n: number) => dialog.getByLabel(`Position of tab stop ${n}`);
    const kind = (n: number) => dialog.getByLabel(`Alignment of tab stop ${n}`);
    const leader = (n: number) => dialog.getByLabel(`Leader of tab stop ${n}`);
    const apply = dialog.getByRole('button', { name: 'Apply' });
    /** Where the B stands, in points from the left margin. */
    const letter = async (): Promise<number> => {
        const { x } = await caretRectAt(page, block(0), 2);
        return (x / (await page.evaluate(() => window.devicePixelRatio))) * 0.75 - 72;
    };

    /* The measuring puts the caret in front of the B. */
    const first = await letter();
    const start = await documentState(page);
    await (await styleTool(page, 'Entry', 'Edit style…')).click();
    await expect(at(1)).toHaveValue('2');
    await expect(kind(1)).toHaveValue('Center');
    await expect(at(2)).toHaveValue('5');
    await expect(leader(2)).toHaveValue('Dot');
    await expect(at(3)).toHaveCount(0);
    /* A stop is one row. */
    const tops = [at(1), kind(1), leader(1)].map((box) =>
        box.evaluate((el) => el.getBoundingClientRect().top),
    );
    expect(new Set(await Promise.all(tops)).size).toBe(1);
    await apply.click();
    await expect(dialog).toHaveCount(0);
    expect(await documentState(page)).toEqual(start);

    await (await styleTool(page, 'Entry', 'Edit style…')).click();
    await dialog.getByRole('button', { name: 'Remove tab stop 1' }).click();
    await dialog.getByRole('button', { name: 'Add tab stop' }).click();
    await expect(at(2)).toBeFocused();
    await expect(at(2)).toHaveValue('5.5');
    /* Two at one place: the dialog says so and stays. */
    await at(2).fill('5');
    await apply.click();
    await expect(dialog.getByRole('alert')).toHaveText('Two tab stops are at the same position.');
    /* What is no position goes back, on the Enter that also means OK. */
    await at(2).fill('99');
    await at(2).press('Enter');
    await expect(dialog.getByRole('alert')).toHaveText('Enter a position up to 22".');
    await page.keyboard.press('Control+a');
    await page.keyboard.type('2.54 cm');
    await apply.click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    expect((await documentState(page)).undoSteps).toBe(start.undoSteps + 1);
    expect(Math.abs((await letter()) - 72)).toBeLessThan(0.9);

    const saved = partXml(await saveThroughFileMenu(page), 'word/styles.xml');
    const entry = /<w:style [^>]*w:styleId="Entry".*?<\/w:style>/s.exec(saved)?.[0] ?? '';
    expect(entry).toContain(
        '<w:tabs><w:tab w:val="left" w:pos="1440"/><w:tab w:val="clear" w:pos="2880"/></w:tabs>',
    );
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await letter()).toBeCloseTo(first, 1);
});

/* Issue #1375 - "Note" is a style on "Frame", which has a red line above. */
test('a style shows and takes lines around its paragraphs', async ({ page }) => {
    test.slow();
    const styles =
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Frame"><w:name w:val="Frame"/><w:qFormat/><w:pPr><w:pBdr><w:top w:val="double" w:sz="6" w:space="3" w:color="FF0000"/></w:pBdr></w:pPr></w:style>' +
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Note"><w:name w:val="Note"/><w:basedOn w:val="Frame"/><w:qFormat/></w:style>';
    const body = '<w:p><w:pPr><w:pStyle w:val="Note"/></w:pPr><w:r><w:t>framed</w:t></w:r></w:p>';
    await openThroughFileMenu(page, storedDocx(documentXml(body), stylesXml(styles)));
    await expect(mirror(page)).toContainText('framed');
    await watchDocument(page);
    const start = await documentState(page);
    const dialog = page.getByRole('dialog', { name: /Edit style/ });
    const edge = (name: string): Locator => dialog.getByRole('button', { name, exact: true });
    const apply = dialog.getByRole('button', { name: 'Apply' });
    /** Whether a red line is above the text, and below it. */
    const red = async (): Promise<boolean[]> => {
        const dpr = await page.evaluate(() => window.devicePixelRatio);
        const { y, h } = await caretRectAt(page, block(0), 0);
        const seen = async (from: number): Promise<boolean> => {
            const points = Array.from({ length: 40 * dpr }, (_, i) => ({
                x: 400 * dpr,
                y: from + i / 2,
            }));
            const inks = await pixels(page, points);
            return inks.some((p) => !!p && p[0] > 180 && p[1] < 90 && p[3] > 200);
        };
        return [await seen(y - 20 * dpr), await seen(y + h)];
    };

    expect(await red()).toEqual([true, false]);
    await (await styleTool(page, 'Note', 'Edit style…')).click();
    await expect(edge('Top border')).toHaveAttribute('aria-pressed', 'true');
    await expect(edge('Bottom border')).toHaveAttribute('aria-pressed', 'false');
    await expect(dialog.getByLabel('Top', { exact: true })).toHaveValue('3');
    await apply.click();
    await expect(dialog).toHaveCount(0);
    expect(await documentState(page)).toEqual(start);

    /* The pen has the line of the style: a click takes it away, another draws
     * it below. */
    await (await styleTool(page, 'Note', 'Edit style…')).click();
    await edge('Top border').click();
    await edge('Bottom border').click();
    await expect(edge('Top border')).toHaveAttribute('aria-pressed', 'false');
    const below = dialog.getByLabel('Bottom', { exact: true });
    await expect(below).toHaveValue('1');
    await below.fill('99');
    await below.press('Enter');
    await expect(dialog.getByRole('alert')).toHaveText('Enter a distance up to 31 pt.');
    await below.fill('2');
    await apply.click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    expect((await documentState(page)).undoSteps).toBe(start.undoSteps + 1);
    expect(await red()).toEqual([false, true]);
    const saved = partXml(await saveThroughFileMenu(page), 'word/styles.xml');
    const note = /<w:style [^>]*w:styleId="Note".*?<\/w:style>/s.exec(saved)?.[0] ?? '';
    expect(note).toContain(
        '<w:pBdr><w:top w:val="none" w:sz="0"/><w:bottom w:val="double" w:sz="6" w:space="2" w:color="FF0000"/></w:pBdr>',
    );
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await red()).toEqual([true, false]);
});

/* Issue #1375 - "Note" is a style on "Base", which says three languages; the
 * characters of "Loud" say one. */
test('a style shows and takes the language of each set', async ({ page }) => {
    test.slow();
    const styles =
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Base"><w:name w:val="Base"/><w:qFormat/><w:rPr><w:lang w:val="de-DE" w:eastAsia="ja-JP" w:bidi="he-IL"/></w:rPr></w:style>' +
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Note"><w:name w:val="Note"/><w:basedOn w:val="Base"/><w:qFormat/></w:style>' +
        '<w:style w:type="character" w:customStyle="1" w:styleId="Loud"><w:name w:val="Loud"/><w:qFormat/><w:rPr><w:lang w:val="fr-FR"/></w:rPr></w:style>';
    const body = '<w:p><w:pPr><w:pStyle w:val="Note"/></w:pPr><w:r><w:t>spoken</w:t></w:r></w:p>';
    await openThroughFileMenu(page, storedDocx(documentXml(body), stylesXml(styles)));
    await expect(mirror(page)).toContainText('spoken');
    await watchDocument(page);
    const start = await documentState(page);
    const dialog = page.getByRole('dialog', { name: /Edit style/ });
    const language = (set: string): Locator =>
        dialog.getByRole('group', { name: set, exact: true }).getByLabel('Language');
    const latin = language('Latin text');
    const complex = language('Complex scripts');
    const apply = dialog.getByRole('button', { name: 'Apply' });
    /** The list of the status bar: what the text at the caret is in. */
    const spoken = page.getByRole('combobox', { name: 'Language' });
    const saved = async (id: string): Promise<string> => {
        const xml = partXml(await saveThroughFileMenu(page), 'word/styles.xml');
        return new RegExp(`<w:style [^>]*w:styleId="${id}".*?</w:style>`, 's').exec(xml)?.[0] ?? '';
    };

    await (await styleTool(page, 'Note', 'Edit style…')).click();
    await expect(latin).toHaveValue('de-DE');
    await expect(complex).toHaveValue('he-IL');
    expect(await complex.locator('option').allTextContents()).toEqual([
        'Arabic (Saudi Arabia)',
        'Arabic (Egypt)',
        'Hebrew',
    ]);
    await apply.click();
    await expect(dialog).toHaveCount(0);
    expect(await documentState(page)).toEqual(start);
    await expect(spoken).toHaveValue('de-DE');

    await (await styleTool(page, 'Note', 'Edit style…')).click();
    await latin.selectOption({ label: 'English (UK)' });
    await complex.selectOption({ label: 'Arabic (Egypt)' });
    await apply.click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    expect((await documentState(page)).undoSteps).toBe(start.undoSteps + 1);
    await expect(spoken).toHaveValue('en-GB');
    /* The East Asian one is the style's beneath, and stays with it. */
    expect(await saved('Note')).toContain('<w:lang w:val="en-GB" w:bidi="ar-EG"/>');
    await page.keyboard.press('Control+z');
    await expect(spoken).toHaveValue('de-DE');

    /* What a character style says nothing of is the paragraph's. */
    await (await styleTool(page, 'Loud', 'Edit style…')).click();
    await expect(latin).toHaveValue('fr-FR');
    await expect(complex.locator('option:checked')).toHaveText('As in the paragraph');
    await complex.selectOption('he-IL');
    await complex.selectOption({ label: 'As in the paragraph' });
    await latin.selectOption('es-ES');
    await apply.click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    expect(await saved('Loud')).toContain('<w:lang w:val="es-ES"/>');
});

/* Issue #1377 - nobody opens the menu, and typing asks for no list. */
test('the box names a style as Undo and Redo leave it', async ({ page }) => {
    await openThroughFileMenu(page, BOOK);
    await expect(mirror(page)).toContainText('The first chapter');
    await editStyle(page, 'Chapter', (dialog) =>
        dialog.getByLabel('Display name', { exact: true }).fill('Part'),
    );
    const trigger = page.locator('.nge-styles__trigger');
    await expect(trigger).toContainText('Part');
    await page.keyboard.press('Control+z');
    await expect(trigger).toContainText('Chapter');
    await page.keyboard.press('Control+y');
    await expect(trigger).toContainText('Part');

    await page.evaluate(() => {
        const asked: string[] = ((window as any).__asked = []);
        const client = (window as any).__engineClient;
        const { dispatch } = client;
        client.dispatch = (cmd: { type: string }, ...rest: unknown[]) => {
            asked.push(cmd.type);
            return dispatch.call(client, cmd, ...rest);
        };
    });
    await page.keyboard.type('New ');
    await expect(mirror(page)).toContainText('New ');
    await settle(page);
    const asked: string[] = await page.evaluate(() => (window as any).__asked);
    expect(asked).toContain('INSERT_TEXT');
    expect(asked).not.toContain('GET_STYLE_GALLERY');
});

/* Issue #1349 - the style has it at once, as text from the ribbon does; the bar
 * under the ribbon names it. */
test('a style takes a font whose file does not come', async ({ page }) => {
    await cairoComesLater(page, (route) => route.abort());
    await boot(page);
    await openThroughFileMenu(page, BOOK);
    await expect(mirror(page)).toContainText('The first chapter');
    await editStyle(page, 'Chapter', async (dialog) => {
        const family = dialog.locator('[data-nge-font-slot="Latin"][data-nge-field="family"]');
        await family.selectOption('cairo');
    });
    const styles = partXml(await saveThroughFileMenu(page), 'word/styles.xml');
    const chapter = /<w:style [^>]*w:styleId="Chapter".*?<\/w:style>/s.exec(styles)?.[0];
    expect(chapter).toContain('w:ascii="Cairo"');
    const notice = page.locator('.nge-recovery-banner__notice[data-kind="awaited-font"]');
    await expect(notice).toContainText('The font “Cairo” could not be loaded');
});
