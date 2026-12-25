import { expect, test, type Page } from '@playwright/test';
import { ribbonTool, settle } from './helpers/editor';
import { blank, keys, oneStep, sameAfterReopening, type, withPictures } from './helpers/arabic';
import { savedMarkers, shownMarkers } from './helpers/lists';

/* Issue #1478 - steps under a point: the Numbering button on the second level of a list
 * numbers that level of that list. It used to make a list of its own, so that Shift+Tab
 * led to the first level of THAT one: a number, where the bullet of the point above was
 * expected. The keys are the ones measured in Word for the web. */

test.beforeEach(({ page }) => {
    test.setTimeout(120_000);
    return withPictures(page);
});

const press = async (page: Page, name: string): Promise<void> => {
    await (await ribbonTool(page, 'Home', name)).click();
    await settle(page);
};

const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

test('steps under a point: Shift+Tab gives the bullet of the point above, and the next steps begin at 1', async ({
    page,
}) => {
    const shown = async (): Promise<unknown[]> =>
        (await shownMarkers(page)).map(({ marker, text }) => [marker, text]);
    await blank(page);
    /* The empty page turns to the right with the first Arabic letter. */
    await type(page, 'م');
    await keys(page, 'Backspace');
    await press(page, 'Bulleted list');
    await type(page, 'أولا\n');
    await keys(page, 'Tab');
    await oneStep(page, () => press(page, 'Numbered list'));
    await expect(button(page, 'Numbered list')).toHaveAttribute('aria-pressed', 'true');
    await type(page, 'أ\nب\n');
    await keys(page, 'Shift+Tab');
    await expect(button(page, 'Bulleted list')).toHaveAttribute('aria-pressed', 'true');
    await type(page, 'ثانيا');
    const point = [
        ['•', 'أولا'],
        ['1.', 'أ'],
        ['2.', 'ب'],
        ['•', 'ثانيا'],
    ];
    expect(await shown()).toEqual(point);
    await keys(page, 'Enter', 'Tab');
    await type(page, 'ج');
    expect(await shown()).toEqual([...point, ['1.', 'ج']]);
    /* What another program reads in the file. */
    expect((await savedMarkers(page)).map(({ marker, text }) => [marker, text])).toEqual([
        ...point,
        ['1.', 'ج'],
    ]);
    await sameAfterReopening(page);
    expect(await shown()).toEqual([...point, ['1.', 'ج']]);
});
