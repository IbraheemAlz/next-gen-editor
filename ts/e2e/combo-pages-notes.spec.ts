import { expect, test, type Page } from '@playwright/test';
import {
    book,
    documentXmlOf,
    heading,
    keys,
    oneStep,
    pages,
    para,
    parts,
    sameAfterReopening,
    start,
    type,
} from './helpers/combo-pages';
import { ribbonTool, settle } from './helpers/editor';

/* Footnotes and the table of contents inside something else: a landscape
 * section, a page break put in front, sections with numbers of their own.
 * Real clicks and keys. */

test.use({ viewport: { width: 1500, height: 1300 } });

const press = async (page: Page, button: string | RegExp): Promise<void> => {
    await (await ribbonTool(page, 'References', button)).click();
    await settle(page);
};
/** `text` in a footnote at the caret, and back to the body. */
const footnote = async (page: Page, text: string): Promise<void> => {
    await press(page, 'Insert footnote');
    await type(page, text);
    await keys(page, 'Escape');
};

test('footnotes of a landscape page: they follow a page break, and the second becomes the first', async ({
    page,
}) => {
    await start(
        page,
        book([{ body: para('one') }, { landscape: true, body: para('two') + para('three') }]),
    );
    await keys(page, 'Control+End');
    await footnote(page, 'Second note');
    await keys(page, 'ArrowUp', 'End');
    await footnote(page, 'First note');
    await type(page, '!');
    expect(await pages(page)).toEqual(['one', 'two1!|three2|1 First note|2 Second note']);
    await keys(page, 'ArrowDown', 'Home');
    await oneStep(page, () => keys(page, 'Control+Enter'), 'the page break');
    expect(await pages(page)).toEqual(['one', 'two1!|1 First note', 'three2|2 Second note']);
    await sameAfterReopening(page);
    await keys(page, 'ArrowDown', 'End');
    await oneStep(page, () => keys(page, 'Backspace', 'Backspace'), 'the first reference');
    expect(await pages(page)).toEqual(['one', 'two', 'three1|1 Second note']);
    await sameAfterReopening(page);
});

test.fixme('the text of a deleted footnote is not in the saved file (#1117)', async ({ page }) => {
    await start(page, book([{ body: para('one') + para('two') }]));
    await keys(page, 'End');
    await footnote(page, 'Kept');
    await keys(page, 'ArrowDown', 'End');
    await footnote(page, 'Confidential');
    await sameAfterReopening(page);
    await keys(page, 'Control+End', 'Backspace');
    expect(await pages(page)).toEqual(['one1|two|1 Kept']);
    const { 'word/footnotes.xml': notes } = await parts(page);
    expect(notes).toContain('Kept');
    expect(notes).not.toContain('Confidential');
});

test('a table of contents counts as its sections do, and Update follows a page break', async ({
    page,
}) => {
    await start(
        page,
        book([
            {
                body: para('Front') + heading('Preface'),
                more: '<w:pgNumType w:fmt="lowerRoman"/>',
            },
            {
                landscape: true,
                body:
                    heading('Chapter one') + para('text') + heading('Chapter two') + para('text'),
                more: '<w:pgNumType w:start="1"/>',
            },
        ]),
    );
    await keys(page, 'End');
    /* Its lines on page 1, without the dots. */
    const contents = async () =>
        (await pages(page))[0]!
            .split('|')
            .filter((line) => !line.startsWith('.'))
            .slice(1, 4);
    await oneStep(page, () => press(page, /Table of Contents/), 'the contents');
    await expect.poll(contents).toEqual(['Prefacei', 'Chapter one1', 'Chapter two1']);
    await keys(page, 'Control+End', 'ArrowUp', 'Home', 'Control+Enter');
    expect(await contents(), 'not before it is asked').toEqual([
        'Prefacei',
        'Chapter one1',
        'Chapter two1',
    ]);
    await oneStep(page, () => press(page, /Update/), 'Update');
    expect(await contents()).toEqual(['Prefacei', 'Chapter one1', 'Chapter two2']);
    /* The page break is still there. */
    expect((await documentXmlOf(page)).match(/<w:br w:type="page"\/>/g)).toHaveLength(1);
    await sameAfterReopening(page);
});
