import { expect, type Locator, type Page } from '@playwright/test';
import { settle } from './editor';

/* Messages that leave by themselves: a toast after four seconds, the red line
 * of the File menu or of a refused copy after six. "There is none" is no
 * `toHaveCount(0)`: that tries again until the message has gone, and passes. */

/** The toast that is up. (`.nge-toast` is always there, empty.) */
export const toast = (page: Page): Locator => page.locator('.nge-toast__message');

/** `message` did not come: read once, after the answer to everything sent. */
export async function expectNoMessage(message: Locator): Promise<void> {
    await settle(message.page());
    expect(await message.allInnerTexts()).toEqual([]);
}
