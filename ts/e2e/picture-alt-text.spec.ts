import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { clickRect, images } from './helpers/images';
import { saveFile } from './helpers/files';
import { drawings, openFixture, select } from './helpers/framed-pictures';
import { PLACES, open, pictureOf, selectIn } from './helpers/picture-places';
import { tool, undoButton } from './helpers/picture-tools';
import { docxOfDocumentXml } from '../src/harness/stored-zip';

/* Issue #896 — what a picture says to somebody who cannot see it: the "Alt
 * Text" of the Picture tab, the screen-reader mirror, one undo step, and
 * the saved markup Word reads. */

test.use({ viewport: { width: 1280, height: 1600 } });

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Alt Text' });
const box = (page: Page) => dialog(page).getByLabel('Describe this for somebody who cannot see it');
const mark = (page: Page) => dialog(page).getByLabel('Mark as decorative');
const ok = (page: Page) => dialog(page).getByRole('button', { name: 'OK', exact: true });
const cancel = (page: Page) => dialog(page).getByRole('button', { name: 'Cancel', exact: true });

/** What a screen reader is told about every picture of the page. */
const spoken = (page: Page): Promise<string[]> =>
    page.locator('.a11y-mirror [role="img"]').evaluateAll((all) => all.map((e) => (e as HTMLImageElement).alt));

async function describe(page: Page, tab?: 'Shape'): Promise<void> {
    await (await tool(page, 'Alt Text', tab)).click();
    await expect(dialog(page)).toBeVisible();
}

test('a picture is described: the mirror, one undo step, the file and back', async ({ page }) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = [
        'The whole flag',
        'The middle of the flag',
        'The flag on its side',
        'The flag with a margin',
        'The mirrored flag, tilted',
    ];
    await expect.poll(() => spoken(page)).toEqual(before);

    /* It opens with what the file says; Cancel and OK without a change make
       no undo step. */
    await select(page, 1);
    await describe(page);
    await expect(box(page)).toHaveValue('The middle of the flag');
    await expect(box(page)).toBeFocused();
    await expect(mark(page)).not.toBeChecked();
    await box(page).fill('Not this');
    await cancel(page).click();
    await expect(dialog(page)).toHaveCount(0);
    await describe(page);
    await expect(box(page)).toHaveValue('The middle of the flag');
    await ok(page).click();
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);
    await expect(undoButton(page)).toBeDisabled();

    /* Two lines, an Arabic one, characters XML has to escape. */
    const says = 'The "middle" <half> & more\nعلم أحمر وأزرق';
    await describe(page);
    await expect(box(page)).toHaveValue('The middle of the flag');
    await page.keyboard.press('Control+a');
    await page.keyboard.type('The "middle" <half> & more');
    await page.keyboard.press('Enter');
    await page.keyboard.type('علم أحمر وأزرق');
    await page.keyboard.press('Control+Enter');
    await expect(dialog(page)).toHaveCount(0);
    const after = before.map((s, i) => (i === 1 ? says : s));
    await expect.poll(() => spoken(page)).toEqual(after);
    /* The picture is still selected, the keyboard is back in the document. */
    await expect(page.locator('.image-handles')).toBeVisible();
    await page.keyboard.press('Control+z');
    await expect.poll(() => spoken(page)).toEqual(before);
    await expect(undoButton(page)).toBeDisabled();
    await page.keyboard.press('Control+y');
    await expect.poll(() => spoken(page)).toEqual(after);

    const saved = await saveFile(page);
    const drawing = drawings(readZipEntry(saved, 'word/document.xml'))[1]!;
    expect(drawing).toContain(
        'descr="The &quot;middle&quot; &lt;half&gt; &amp; more&#xA;علم أحمر وأزرق"',
    );
    await open(page, saved);
    await expect.poll(() => spoken(page)).toEqual(after);
    await select(page, 1);
    await describe(page);
    await expect(box(page)).toHaveValue(says);
});

test('a decorative picture is passed over, and keeps its text for later', async ({ page }) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const all = await spoken(page);
    expect(all).toHaveLength(5);
    const others = all.filter((_, i) => i !== 0);

    await select(page, 0);
    await describe(page);
    await expect(box(page)).toHaveValue('The whole flag');
    await mark(page).check();
    await expect(box(page)).toBeDisabled();
    await expect(box(page)).toHaveValue('The whole flag');
    await ok(page).click();
    await expect.poll(() => spoken(page)).toEqual(others);

    const saved = await saveFile(page);
    const drawing = drawings(readZipEntry(saved, 'word/document.xml'))[0]!;
    expect(drawing).toContain('descr="The whole flag"');
    expect(drawing).toContain('<a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}">');
    expect(drawing).toMatch(/<adec:decorative [^>]*val="1"\/>/);

    await open(page, saved);
    await expect.poll(() => spoken(page)).toEqual(others);
    await select(page, 0);
    await describe(page);
    await expect(mark(page)).toBeChecked();
    await expect(box(page)).toBeDisabled();
    await mark(page).uncheck();
    await expect(box(page)).toBeEnabled();
    await expect(box(page)).toHaveValue('The whole flag');
    await ok(page).click();
    await expect.poll(() => spoken(page)).toEqual(all);
    await page.keyboard.press('Control+z');
    await expect.poll(() => spoken(page)).toEqual(others);
});

for (const place of PLACES) {
    /* The mirror passes over a table in a table cell (#198): the box says it. */
    const heard = place.name !== 'a table in a table cell';
    test(`a picture in ${place.name} is described, saved and read again`, async ({ page }) => {
        test.setTimeout(60_000);
        await boot(page);
        await open(page, place.docx());
        await place.enter(page);
        await selectIn(page, place);
        await describe(page);
        await expect(box(page)).toHaveValue('');
        await box(page).fill(`Seen in ${place.name}`);
        await ok(page).click();
        await expect(dialog(page)).toHaveCount(0);
        if (heard) await expect.poll(() => spoken(page)).toContain(`Seen in ${place.name}`);

        const saved = await saveFile(page);
        expect(readZipEntry(saved, place.part)).toContain(`descr="Seen in ${place.name}"`);
        await open(page, saved);
        await place.enter(page);
        if (heard) {
            await pictureOf(page, place);
            await expect.poll(() => spoken(page)).toContain(`Seen in ${place.name}`);
            return;
        }
        await selectIn(page, place);
        await describe(page);
        await expect(box(page)).toHaveValue(`Seen in ${place.name}`);
    });
}

test('what is typed before the engine has answered stays', async ({ page }) => {
    test.setTimeout(60_000);
    await openFixture(page);
    await select(page, 0);
    await page.evaluate(() => {
        const client = (window as any).__engineClient;
        const real = client.dispatch.bind(client);
        client.dispatch = async (cmd: { type: string }, ...rest: unknown[]) => {
            const evt = await real(cmd, ...rest);
            if (cmd.type === 'GET_PICTURE_DETAILS') await new Promise((r) => setTimeout(r, 700));
            return evt;
        };
    });
    await describe(page);
    await page.keyboard.type('Typed at once');
    /* OK waits for the answer: it has to know what there was. */
    await ok(page).click();
    await expect(dialog(page)).toHaveCount(0);
    await expect.poll(() => spoken(page)).toContain('Typed at once');
    expect(await spoken(page)).not.toContain('The whole flag');
});

test('a shape is described like a picture; a horizontal line has nothing to say', async ({
    page,
}) => {
    test.setTimeout(60_000);
    const document = readFileSync(
        fileURLToPath(
            new URL('../../crates/format-docx/tests/fixtures/shapes_document.xml', import.meta.url),
        ),
        'utf8',
    );
    await boot(page);
    await open(page, docxOfDocumentXml(document));
    await expect.poll(async () => (await images(page)).length).toBeGreaterThan(10);
    const all = await images(page);

    /* One that stands in the text: over a floating one lies text. */
    await clickRect(page, all.find((i) => !i.floating)!.rect);
    await describe(page, 'Shape');
    await box(page).fill('A blue rectangle');
    await ok(page).click();
    await expect.poll(() => spoken(page)).toContain('A blue rectangle');
    const saved = await saveFile(page);
    expect(readZipEntry(saved, 'word/document.xml')).toContain('descr="A blue rectangle"');

    const rule = (all as Array<(typeof all)[number] & { line?: boolean }>).find((i) => i.line)!;
    await clickRect(page, rule.rect);
    await expect(await tool(page, 'Size and Position…', 'Shape')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Alt Text', exact: true })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Wrap Text', exact: true })).toHaveCount(0);
});
