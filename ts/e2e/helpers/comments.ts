import type { Locator, Page } from '@playwright/test';
import { settle } from './editor';

/* Comments as a user reads and answers them: the cards beside the page. */

/** The cards of the column, in the order of the text. */
export const cards = (page: Page): Locator => page.locator('.nge-cm__card');

/** The card that says `text`. */
export const card = (page: Page, text: string): Locator => cards(page).filter({ hasText: text });

/** What the document says about a comment or a reply. */
export interface CommentRow {
    id: number;
    author: string;
    text: string;
    resolved: boolean;
    parent_id?: number;
    start_offset: number;
    end_offset: number;
}

export const commentRows = (page: Page): Promise<CommentRow[]> =>
    page.evaluate(() => (window as any).__engineClient.commentsSnapshot());

/** The whole document is `text` now, typed over what was there. */
export async function write(page: Page, text: string): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(text);
    await settle(page);
}

const range = (from: number, to: number, block: number) => {
    const at = (offset: number) => ({ path: { steps: [{ kind: 'BLOCK', idx: block }] }, offset });
    return { start: at(from), end: at(to) };
};

/** Setup: these characters of the paragraph `block` are selected; the caret
 *  stands there when `to` is left out. */
export async function select(page: Page, from: number, to = from, block = 0): Promise<void> {
    await page.evaluate(
        (range) => (window as any).__dispatch({ type: 'SET_SELECTION', range, caret: range.end }),
        range(from, to, block),
    );
    await settle(page);
}

/** Setup: somebody else's comment on these characters, its card listed. */
export async function comment(
    page: Page,
    text: string,
    from: number,
    to: number,
    block = 0,
): Promise<void> {
    await page.evaluate(
        ({ text, range }) =>
            (window as any).__dispatch({ type: 'INSERT_COMMENT', range, text, author: 'Reviewer' }),
        { text, range: range(from, to, block) },
    );
    await card(page, text).waitFor();
}
