import { test, expect } from '@playwright/test';
import { capture } from '../../tools/visual-diff/capture.mjs';

/* Issue #958 — the page-image farm (`tools/visual-diff`) photographed an empty
   page on a busy machine: the engine had painted, but its worker had no time
   yet to hand the picture on. */
test('a page image shows the painted page, however late the worker hands it on', async ({ page }) => {
    const size = { width: 595, height: 842 };
    const url = '/?test=docx-round-trip';
    await page.setViewportSize(size);
    const calm = await capture(page, url, size);

    /* Right after it says that it has painted, the worker is busy. */
    await page.route(/engine\.worker\.ts/, async (route) => {
        const script = await route.fetch();
        const busy = `const post = self.postMessage.bind(self);
            self.postMessage = (message, transfer) => {
                post(message, transfer);
                if (message?.type !== 'PAINT_RESULT') return;
                queueMicrotask(() => { for (const end = performance.now() + 500; performance.now() < end; ); });
            };\n`;
        await route.fulfill({ response: script, body: busy + (await script.text()) });
    });
    expect((await capture(page, url, size)).equals(calm)).toBe(true);
});
