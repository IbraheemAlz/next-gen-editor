import { expect, test } from '@playwright/test';
import { at, blank, keys, open, spoken, times, type } from './helpers/arabic';
import { documentXml, storedDocx } from './helpers/docx';

/* Epic #555, measured in Word for the web and in Google Docs on 2026-12-25:
 * Left and Right go by the TEXT. The way the paragraph is read says which key
 * leads on, inside a word that is read the other way and out of a table cell
 * too. What is typed shows where the caret is. */

test('Left and Right go letter by letter through a word that is read the other way', async ({
    page,
}) => {
    test.setTimeout(120_000);
    const english = 'hello مرحبا world';
    await blank(page);
    await type(page, english);
    await keys(page, 'Home');
    await times(page, 'ArrowRight', 8);
    expect(await at(page, english)).toBe('hello مر|حبا world');
    await times(page, 'Shift+ArrowRight', 2);
    expect(await at(page, english)).toBe('hello مر[حب]ا world');
    await type(page, 'س');
    expect(await spoken(page)).toEqual(['ltr: hello مرسا world']);
    await keys(page, 'Control+z', 'End');
    await times(page, 'ArrowLeft', 8);
    expect(await at(page, english)).toBe('hello مرح|با world');
    await keys(page, 'Shift+ArrowLeft', 'Shift+ArrowLeft', 'Shift+ArrowRight');
    expect(await at(page, english)).toBe('hello مر[ح]با world');

    const arabic = 'مرحبا hello عالم';
    await blank(page);
    await type(page, arabic);
    await keys(page, 'Home');
    await times(page, 'ArrowLeft', 8);
    expect(await at(page, arabic)).toBe('مرحبا he|llo عالم');
    await times(page, 'Shift+ArrowLeft', 2);
    expect(await at(page, arabic)).toBe('مرحبا he[ll]o عالم');
    await type(page, 'y');
    expect(await spoken(page)).toEqual(['rtl: مرحبا heyo عالم']);
    await keys(page, 'Control+z', 'End');
    await times(page, 'ArrowRight', 6);
    expect(await at(page, arabic)).toBe('مرحبا hell|o عالم');
});

/** Two rows of three cells between two paragraphs. */
function table(words: string[], rtlTable: boolean, rtlText: boolean): Uint8Array {
    const [bidi, mark] = rtlText ? ['<w:bidi/>', '<w:rtl/>'] : ['', ''];
    const p = (text: string): string =>
        `<w:p><w:pPr>${bidi}</w:pPr><w:r><w:rPr>${mark}</w:rPr><w:t>${text}</w:t></w:r></w:p>`;
    const cell = (text: string): string =>
        `<w:tc><w:tcPr><w:tcW w:w="2400" w:type="dxa"/></w:tcPr>${p(text)}</w:tc>`;
    const row = (cells: string[]): string => `<w:tr>${cells.map(cell).join('')}</w:tr>`;
    return storedDocx(
        documentXml(
            p(words[0]!) +
                `<w:tbl><w:tblPr>${rtlTable ? '<w:bidiVisual/>' : ''}<w:tblW w:w="7200" w:type="dxa"/></w:tblPr>` +
                `<w:tblGrid>${'<w:gridCol w:w="2400"/>'.repeat(3)}</w:tblGrid>` +
                row(words.slice(1, 4)) +
                row(words.slice(4, 7)) +
                '</w:tbl>' +
                p(words[7]!),
        ),
    );
}

for (const [what, rtlTable, words, on, back] of [
    [
        'English text in a right-to-left table',
        true,
        ['front', 'one', 'two', 'three', 'four', 'five', 'six', 'behind'],
        'ArrowRight',
        'ArrowLeft',
    ],
    [
        'Arabic text in a left-to-right table',
        false,
        ['قبل', 'واحد', 'اثنان', 'ثلاثة', 'أربعة', 'خمسة', 'ستة', 'بعد'],
        'ArrowLeft',
        'ArrowRight',
    ],
] as const) {
    test(`an arrow leaves a cell for the next one in the text: ${what}`, async ({ page }) => {
        test.setTimeout(120_000);
        await blank(page);
        await open(page, table([...words], rtlTable, on === 'ArrowLeft'));
        const text = async (): Promise<string[]> => (await spoken(page)).map((line) => line.slice(5));
        expect(await text()).toEqual([...words]);

        await keys(page, 'Control+Home');
        for (let n = 1; n < words.length; n++) {
            await keys(page, 'End', on);
            await type(page, '+');
        }
        expect(await text(), `${on} at the end of a cell`).toEqual(
            words.map((word, n) => (n > 0 ? `+${word}` : word)),
        );
        for (let n = 1; n < words.length; n++) {
            await keys(page, 'Home', back);
            await type(page, '=');
        }
        expect(await text(), `${back} at the start of a cell`).toEqual(
            words.map((word, n) => `${n > 0 ? '+' : ''}${word}${n < words.length - 1 ? '=' : ''}`),
        );
    });
}
