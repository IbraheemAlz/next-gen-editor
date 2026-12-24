import { test, expect } from '@playwright/test';
import {
    copyKeys,
    count,
    editorPage,
    pasteKeys,
    putOnClipboard,
    savedXml,
} from './helpers/clipboard';
import { settle } from './helpers/editor';

/* Issue #1038 — a line break is part of its paragraph. It used to leave as a
 * raw U+2028, which a browser and Word show as nothing, and a pasted `<br>`
 * started a new paragraph. Two tabs, the real keyboard, the system clipboard;
 * what arrived is read from the saved document. */

test.use({ viewport: { width: 1280, height: 1400 } });

test('Shift+Enter stays a line break through a copy, here and in another document', async ({
    context,
}) => {
    const a = await editorPage(context);
    await a.keyboard.type('first');
    await a.keyboard.press('Shift+Enter');
    await a.keyboard.type('second  line');
    await settle(a);
    await a.keyboard.press('Control+a');
    const copied = await copyKeys(a, 'second');
    expect(copied['text/html']).toContain('first<br>');
    expect(copied['text/plain']!.replaceAll('\r\n', '\n')).toBe('first\nsecond  line');

    /* Behind the text it came from: one paragraph more, with one break. */
    await a.keyboard.press('ArrowRight');
    await a.keyboard.press('Enter');
    await pasteKeys(a);
    const own = await savedXml(a);
    expect(count(own, '<w:br/>')).toBe(2);
    expect(count(own, /<w:p[ >]/)).toBe(2);
    expect(count(own, 'second  line')).toBe(2);

    const b = await editorPage(context);
    await pasteKeys(b);
    const other = await savedXml(b);
    expect(count(other, '<w:br/>')).toBe(1);
    expect(count(other, /<w:p[ >]/)).toBe(1);
    expect(other).toContain('second  line');
});

test('a <br> between two words is a line break, the last one of a block is none', async ({
    context,
}) => {
    const page = await editorPage(context);
    await putOnClipboard(
        page,
        '<html><body><!--StartFragment--><p class=MsoNormal>one<br>\ntwo<br></p>' +
            '<p class=MsoNormal><o:p>&nbsp;</o:p></p><div>three</div><!--EndFragment--></body></html>',
        'one\ntwo\n\nthree',
    );
    await pasteKeys(page);
    const xml = await savedXml(page);
    expect(count(xml, '<w:br/>')).toBe(1);
    expect(count(xml, /<w:p[ >]/)).toBe(3);
    expect(xml).not.toContain('\u00a0');
});
