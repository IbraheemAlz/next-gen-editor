import type { Page, Request, Route } from '@playwright/test';

/* Cairo is loaded at the start, for the Arabic of a new document, and so is every
 * other font of the lists. What happens with a font whose file has to come first
 * (one of a list to come, one of the user's own) is tested with Cairo taken out of
 * the start. The menus fetch the same file for themselves, whatever is done here. */

export const CAIRO_FILE = '**/Cairo-Regular.ttf';

/** Whether the editor asks for the file, not the menus. */
export const forText = (request: Request): boolean => request.resourceType() === 'fetch';

/** Call it before `boot`: Cairo comes when it is chosen or named, with `file` as the
 *  answer to the editor, or as it is. */
export async function cairoComesLater(
    page: Page,
    file: (route: Route) => Promise<void> = (route) => route.fallback(),
): Promise<void> {
    await page.route('**/fonts.json', async (route) => {
        const fonts = await (await route.fetch()).json();
        const defaults = fonts.defaults.filter((id: string) => id !== 'cairo');
        await route.fulfill({ json: { ...fonts, defaults } });
    });
    await page.route(CAIRO_FILE, (route) =>
        forText(route.request()) ? file(route) : route.fallback(),
    );
}
