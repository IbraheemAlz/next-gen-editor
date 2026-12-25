import { expect, test, type Page } from '@playwright/test';
import { ribbonTool, settle } from './helpers/editor';
import { copied } from './helpers/clipboard';
import { decide, decideAll, reviewRows, setTracking } from './helpers/review';
import {
    at,
    blank,
    file,
    keys,
    oneStep,
    sameAfterReopening,
    spoken,
    times,
    type,
    withPictures,
    xmlOf,
} from './helpers/arabic';

/* An Arabic document from the first word to the printed page, part 7: finding
 * and replacing words, comments and tracked changes, copy and paste. */

test.use({ permissions: ['clipboard-read', 'clipboard-write'] });
test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

const press = async (
    page: Page,
    tab: Parameters<typeof ribbonTool>[1],
    name: string,
): Promise<void> => {
    await (await ribbonTool(page, tab, name)).click();
    await settle(page);
};

test('find reads past harakat and tatweel, replace takes a longer word, in the text, a note and a header', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'كِتَاب وكتـــاب وكتاب.\nWord كتاب 2024');
    await press(page, 'References', 'Insert footnote');
    await type(page, 'كتاب في الحاشية');
    await keys(page, 'Escape');
    await press(page, 'Insert', 'Edit header');
    await type(page, 'كتاب الرأس، أحمد واحمد');
    await keys(page, 'Escape', 'Control+Home');

    const pane = page.locator('.nge-navigation');
    const count = pane.locator('.nge-navigation__count > p');
    const word = pane.getByLabel('Search in document');
    await keys(page, 'Control+h');
    /* As they are written: harakat and tatweel do not count, the hamza does. */
    for (const [what, n] of [['أحمد', 1], ['كتاب', 6]] as const) {
        await word.fill(what);
        await expect(count).toHaveText(new RegExp(`of ${n}$`));
    }
    await expect(pane.locator('.nge-navigation__row b')).toHaveText([
        'كِتَاب',
        'كتـــاب',
        'كتاب',
        'كتاب',
        'كتاب',
        'كتاب',
    ]);
    await pane.getByRole('textbox', { name: 'Replace with' }).fill('مخطوطة قديمة');
    const before = await file(page);
    await pane.getByRole('button', { name: 'Replace All' }).click();
    await expect(pane.locator('.nge-navigation__done')).toContainText('6');
    expect(await spoken(page)).toEqual([
        'rtl: مخطوطة قديمة ومخطوطة قديمة ومخطوطة قديمة.',
        'rtl: Word مخطوطة قديمة 20241',
        'rtl: 1 مخطوطة قديمة في الحاشية',
        'rtl: مخطوطة قديمة الرأس، أحمد واحمد',
    ]);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await keys(page, 'Control+z');
    expect(await file(page), 'one step back').toEqual(before);
});

test('a comment on two words, then tracked changes: Reject All gives back the line, Accept All the new one', async ({
    page,
}) => {
    const text = 'ذهب الولد إلى المدرسة Word صباحا.';
    await blank(page);
    await type(page, text);
    await keys(page, 'Home', 'Control+ArrowLeft', 'Control+Shift+ArrowLeft', 'Control+Shift+ArrowLeft');
    expect(await at(page, text)).toBe('ذهب [الولد إلى ]المدرسة Word صباحا.');
    await press(page, 'Review', 'New comment');
    await page.getByPlaceholder('Comment text…').fill('من هو؟ (راجع Word)');
    await page.getByRole('button', { name: 'Comment', exact: true }).click();
    await settle(page);
    const words = page.locator('.nge-cm__card .nge-cm__text');
    await expect(words).toHaveText('من هو؟ (راجع Word)');
    expect(await words.evaluate((el) => getComputedStyle(el).direction)).toBe('rtl');

    await setTracking(page, true);
    await keys(page, 'Home', 'Control+ArrowLeft', 'Control+Shift+ArrowLeft');
    /* The space behind a word selected with the keys is typed over too (#723). */
    await type(page, 'الطالب ');
    await keys(page, 'End');
    await type(page, ' أمس');
    await expect(reviewRows(page)).toHaveCount(2);
    await sameAfterReopening(page);
    await expect(reviewRows(page)).toHaveCount(2);

    const lines = async (): Promise<string> => (await spoken(page))[0]!;
    await decideAll(page, 'Reject');
    expect(await lines()).toBe(`rtl: ${text}`);
    await keys(page, 'Control+z');
    await expect(reviewRows(page)).toHaveCount(2);
    await decide(reviewRows(page).last(), 'Reject');
    await expect(reviewRows(page)).toHaveCount(1);
    await decideAll(page, 'Accept');
    expect(await lines()).toBe('rtl: ذهب الطالب إلى المدرسة Word صباحا.');
});

test('copied from an Arabic line into an English one and back: every word keeps its direction', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'نص عربي Word 25.\n');
    await press(page, 'Home', 'Left to right');
    await type(page, 'English text ');
    const paste = async (key: string): Promise<void> => {
        const before = (await spoken(page)).join('\n');
        await page.keyboard.press(key);
        await expect.poll(async () => (await spoken(page)).join('\n')).not.toBe(before);
    };
    await keys(page, 'Control+Home');
    await times(page, 'Control+Shift+ArrowLeft', 2);
    await copied(page, () => page.keyboard.press('Control+c'));
    await keys(page, 'Control+End');
    await oneStep(page, () => paste('Control+v'));
    await type(page, 'end');
    expect(await spoken(page)).toEqual(['rtl: نص عربي Word 25.', 'ltr: English text نص عربي end']);
    expect(await xmlOf(page)).toMatch(/<w:rtl\/><\/w:rPr><w:t[^>]*>نص عربي ?<\/w:t>/);

    /* An English word behind the first Arabic one, with its look and without. */
    await keys(page, 'Home', 'Control+Shift+ArrowRight');
    await copied(page, () => page.keyboard.press('Control+c'));
    for (const key of ['Control+v', 'Control+Shift+v']) {
        await keys(page, 'Control+Home', 'Control+ArrowLeft');
        await oneStep(page, () => paste(key));
        expect((await spoken(page))[0]).toBe('rtl: نص English عربي Word 25.');
        await keys(page, 'Control+z');
    }

    /* The whole Arabic line behind the English one: it stays right-to-left. */
    await keys(page, 'Control+Home', 'Shift+ArrowDown');
    await copied(page, () => page.keyboard.press('Control+c'));
    await keys(page, 'Control+End', 'Enter');
    await paste('Control+v');
    expect((await spoken(page)).slice(0, 3)).toEqual([
        'rtl: نص عربي Word 25.',
        'ltr: English text نص عربي end',
        'rtl: نص عربي Word 25.',
    ]);
    await sameAfterReopening(page);
});
