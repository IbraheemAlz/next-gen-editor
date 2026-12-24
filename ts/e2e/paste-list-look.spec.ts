import { expect, test, type Page } from '@playwright/test';
import { copyKeys, editorPage, pasteKeys, putOnClipboard } from './helpers/clipboard';
import { settle } from './helpers/editor';
import { savedMarkers, shownMarkers } from './helpers/lists';

/* Issue #1063 — a list copied from Word kept how it counts and lost what else
 * stands in front of its items: `a)` came as `a.`, a list that starts at 4
 * began at 1, a tick was a bullet. */

/** A copy from Word: three levels in the `@list` rules of its style sheet. */
const item = (level: number, text: string): string =>
    `<p class=MsoListParagraph style='text-indent:-.25in;mso-list:l0 level${level} lfo1'>` +
    `<![if !supportLists]><span style='mso-list:Ignore'>?</span><![endif]>${text}<o:p></o:p></p>`;
const WORD = `<html xmlns:o="urn:schemas-microsoft-com:office:office"><head>
<meta name=ProgId content=Word.Document><style><!--
@list l0 {mso-list-id:1203052880; mso-list-type:hybrid;}
@list l0:level1 {mso-level-start-at:4; mso-level-number-format:alpha-lower;
 mso-level-text:"%1\\)"; mso-level-number-position:left; text-indent:-.25in;}
@list l0:level2 {mso-level-text:"%1\\.%2"; mso-level-number-position:left;}
@list l0:level3 {mso-level-number-format:bullet; mso-level-text:\\F0FC; font-family:Wingdings;}
--></style></head><body><!--StartFragment-->${item(1, 'one')}${item(2, 'deep')}${item(
    3,
    'done',
)}${item(1, 'two')}<!--EndFragment--></body></html>`;

const lines = (found: Array<{ text: string; marker: string | null }>): string[] =>
    found.filter((l) => l.marker !== null).map((l) => `${l.marker} ${l.text.trim()}`);

const shown = async (page: Page): Promise<string[]> => lines(await shownMarkers(page));

test('a list from Word keeps its numbers and its ticks, here and in the next document', async ({
    context,
}) => {
    test.setTimeout(90_000);
    const want = ['d) one', 'd.1 deep', '✔ done', 'e) two'];
    const a = await editorPage(context, 'Tasks');
    await a.keyboard.press('Enter');
    await putOnClipboard(a, WORD, 'one\ndeep\ndone\ntwo');
    await pasteKeys(a);
    await expect.poll(() => shown(a)).toEqual(want);
    /* What Word shows when it opens the saved file: the tick is a code of the
     * font "Wingdings" there. */
    expect(lines(await savedMarkers(a))).toEqual(want.map((l) => l.replace('✔', '\uF0FC')));

    /* Copied here and pasted into another document. */
    await a.keyboard.press('Control+a');
    await copyKeys(a, 'done');
    const b = await editorPage(context);
    await pasteKeys(b);
    await expect.poll(() => shown(b)).toHaveLength(4);
    const markers = (await shown(b)).map((l) => l.split(' ')[0]);
    expect(markers[1]).toMatch(/\.1$/);
    expect(markers[2]).toBe('✔');
    expect([markers[0], markers[3]]).toEqual(['a)', 'b)']);

    await b.keyboard.press('Control+z');
    await settle(b);
    expect(await shown(b)).toEqual([]);
});
