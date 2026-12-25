/* Issue #837 - a copy with pictures the clipboard has no room for (it carries
 * 16 MiB of them), from one tab of the editor to another. Its HTML only names
 * those pictures; this browser keeps them beside the clipboard until the next
 * copy, a day at most. Two pages of one context are two tabs. */
import { expect, test, type Page } from '@playwright/test';
import { copied, editorPage, firePaste } from './helpers/clipboard';
import { documentText, settle } from './helpers/editor';
import { crash } from './helpers/event-log';
import {
    GREEN,
    RED,
    expectPainted,
    images,
    insertPng,
    textWithPictures,
    waitForImages,
} from './helpers/images';
import { MIB, forgetKept, heavyPng, insertPicture, keptPictures } from './helpers/large-pictures';

const REDDISH: [number, number, number] = [0xd0, 0x20, 0x20];

const notice = (page: Page) => page.locator('.nge-recovery-banner[data-kinds~="paste-notes"]');

/** Ctrl+C on the selection, or another way to copy it. */
const copyWith = async (page: Page, keys = 'Control+c'): Promise<string> => {
    await page.bringToFront();
    const clip = await copied(page, () => page.keyboard.press(keys));
    return String(clip['text/html']);
};

test('a 20 MiB picture goes to another tab, and a crash there does not lose it', async ({
    context,
}) => {
    test.setTimeout(120_000);
    const a = await editorPage(context, 'from ');
    await insertPicture(a, heavyPng(160, 100, REDDISH, 20 * MIB));
    const [there] = await waitForImages(a, 1);
    const html = await copyWith(a);
    expect(html, 'the clipboard has the name only').toContain('data-nge-media="too-large"');
    expect(html.length).toBeLessThan(2000);

    /* The other document has a picture of its own under the very same key. */
    const b = await editorPage(context, 'to ');
    await insertPng(b, GREEN, { width: 60, height: 40 });
    const [own] = await waitForImages(b, 1);
    expect(own!.media_key).toBe(there!.media_key);
    await b.keyboard.press('End');
    await b.keyboard.press('Control+v');
    const [, pasted] = await waitForImages(b, 2);
    expect(pasted!.width_emu).toBe(there!.width_emu);
    expect(pasted!.height_emu).toBe(there!.height_emu);
    await expectPainted(b, pasted!.rect, RED);
    await expectPainted(b, (await images(b))[0]!.rect, GREEN);
    await expect(notice(b)).toHaveCount(0);

    /* The log of this tab has the picture itself: no other tab is asked. */
    await forgetKept(b);
    await a.close();
    await crash(b);
    const [, back] = await waitForImages(b, 2);
    await expectPainted(b, back!.rect, RED);

    await b.keyboard.press('Control+z');
    await expect.poll(async () => (await images(b)).length).toBe(1);
    expect((await documentText(b)).trim()).toBe('to');
    /* It was one step (issue #1125): the next one is the picture of this tab. */
    await b.keyboard.press('Control+z');
    await expect.poll(async () => (await images(b)).length).toBe(0);
});

test('text with many pictures arrives whole, in one step, in front of what is typed next', async ({
    context,
}) => {
    test.setTimeout(120_000);
    const a = await editorPage(context, 'one ');
    for (const [i, word] of [' two ', ' three ', ' four'].entries()) {
        await insertPicture(a, heavyPng(120, 80, REDDISH, 7 * MIB));
        await waitForImages(a, i + 1);
        await a.keyboard.type(word);
    }
    await a.keyboard.press('Control+a');
    await settle(a);
    const html = await copyWith(a);
    expect(html.split('data-nge-media="too-large"'), 'two of them fit').toHaveLength(2);

    const b = await editorPage(context, 'start ');
    await b.keyboard.press('Control+v');
    await b.keyboard.type(' end');
    const pictures = await waitForImages(b, 3);
    for (const p of pictures) await expectPainted(b, p.rect, RED);
    expect(await textWithPictures(b)).toBe('start one \ufffc two \ufffc three \ufffc four end');
    await b.keyboard.press('End');
    await b.keyboard.press('Control+z');
    await b.keyboard.press('Control+z');
    await expect.poll(async () => (await images(b)).length).toBe(0);
    expect(await documentText(b)).toBe('start ');
});

test('a picture nobody has any more is told in words; the text goes in', async ({ context }) => {
    test.setTimeout(120_000);
    const a = await editorPage(context, 'words ');
    await insertPicture(a, heavyPng(160, 100, REDDISH, 20 * MIB));
    await waitForImages(a, 1);
    await a.keyboard.press('Control+a');
    await settle(a);
    await copyWith(a);
    await expect.poll(() => keptPictures(a)).toHaveLength(1);
    await forgetKept(a);

    const b = await editorPage(context, 'got: ');
    /* As the ribbon's Paste reads it, without an event. */
    await firePaste(b);
    await expect(notice(b)).toContainText('1 picture was not pasted');
    await expect(notice(b)).toContainText(
        '1 picture is too large for the clipboard, and this browser has no copy of it',
    );
    expect(await documentText(b)).toBe('got: words ');
    expect(await images(b)).toEqual([]);

    /* The document it was copied from has it still. */
    await a.bringToFront();
    await a.keyboard.press('Control+End');
    await a.keyboard.press('Control+v');
    await waitForImages(a, 2);
    await expect(notice(a)).toHaveCount(0);
});

test('the pictures of a cut stay until the next copy, and no longer', async ({ context }) => {
    test.setTimeout(120_000);
    const a = await editorPage(context, 'x');
    await insertPicture(a, heavyPng(160, 100, REDDISH, 17 * MIB));
    await waitForImages(a, 1);
    await copyWith(a, 'Control+x');
    await waitForImages(a, 0);
    const b = await editorPage(context);
    await b.keyboard.press('Control+v');
    const [pasted] = await waitForImages(b, 1);
    await expectPainted(b, pasted!.rect, RED);
    expect((await keptPictures(b)).map((bytes) => Math.floor(bytes / MIB))).toEqual([17]);

    await a.bringToFront();
    await a.keyboard.press('Control+a');
    await settle(a);
    await copyWith(a);
    await expect.poll(() => keptPictures(a)).toEqual([]);
});
