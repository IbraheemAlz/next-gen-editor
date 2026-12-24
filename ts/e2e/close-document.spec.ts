import { test, expect } from '@playwright/test';
import { boot, burst, documentText } from './helpers/editor';
import { eventLog, snapshotted } from './helpers/event-log';

/* Issue #338 — `closeDocument()` on the @nge/core facade used to dispatch
 * CLOSE_DOCUMENT into a `phase3_stub` (a promise that always resolved to
 * `Event::Error`). It now resets the engine to the seeded empty document:
 * typed text, undo history and the accessibility mirror are gone, and the
 * worker pins the next event-log snapshot as the new document's base
 * (`CommandMeta.new_document`, the #268 pinning set derived from
 * `bridge::meta`). Driven through `window.__engineClient` — the same handle
 * the manual QA step uses. */

test('closeDocument() resets to the empty document, clears undo + the a11y mirror, re-pins the log base', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    /* The boot snapshot is the session's first pinned base. */
    await snapshotted(page);
    const bootPin = (await eventLog(page)).pinned;
    expect(bootPin).not.toBeNull();

    /* The boot document carries the shell's seeded sample text; typing
       lands at the caret in front of it. */
    await burst(page, ['Closing ', 'time']);
    expect(await documentText(page)).toContain('Closing time');
    await expect(page.locator('.a11y-mirror')).toContainText('Closing time');

    const reply = await page.evaluate(async () => {
        const client = (window as any).__engineClient;
        const evt = await client.dispatch({ type: 'CLOSE_DOCUMENT' });
        return {
            type: evt.type as string,
            canUndo: evt.can_undo as boolean,
            canRedo: evt.can_redo as boolean,
            start: evt.range?.start?.offset as number,
        };
    });
    expect(reply).toEqual({ type: 'SELECTION_CHANGED', canUndo: false, canRedo: false, start: 0 });

    expect(await documentText(page)).toBe('');
    /* Undo has nothing to restore: the typed text stays gone. */
    await page.evaluate(() => (window as any).__dispatch({ type: 'UNDO' }));
    expect(await documentText(page)).toBe('');
    /* The accessibility mirror followed the mutation signal. */
    await expect(page.locator('.a11y-mirror')).not.toContainText('Closing');
    /* CLOSE_DOCUMENT is logged, and the snapshot after it is pinned. */
    await snapshotted(page);
    expect((await eventLog(page)).pinned).toBeGreaterThan(bootPin!);

    /* The engine keeps working on the fresh document. */
    await burst(page, ['fresh']);
    expect(await documentText(page)).toBe('fresh');
});
