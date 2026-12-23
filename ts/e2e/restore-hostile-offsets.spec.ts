import { test, expect, type Page } from '@playwright/test';
import { boot } from './helpers/editor';

/* Issue #686 - a restored snapshot's byte offsets are repaired, so the
 * recovered document paints and copies instead of trapping the worker.
 *
 * `StyleRun { start, end }` and `InlineObject.at` are plain integers in a
 * crash-recovery snapshot. Nothing validated them on restore: a span ending
 * inside a multi-byte character reached the layout's width probe and the
 * clipboard serializer (`html.rs` slices `p.text[start..end]` with it), the
 * worker trapped, and crash recovery restored the SAME snapshot again. Now
 * `Engine::restore_snapshot` runs `DocumentTree::repair_text_offsets` over
 * every undo-window entry.
 *
 * HOW THE SPEC PRODUCES THE HOSTILE SNAPSHOT (setup through `__dispatch`, the
 * #485 `save-notes.spec.ts` technique): a real document `first / aéb / last`
 * with `aé` bold is snapshotted; every MessagePack `StyleRun` reading
 * `{start: 0, end: 3}` is patched in place to `end: 2` - the middle of `é`
 * (bytes 1..3). No command can produce that span; a planted or corrupted
 * IndexedDB row can. `RECOVER` installs it.
 *
 * The behaviour under test then goes through the REAL UI: Ctrl+A and Ctrl+C
 * on the hidden textarea (the copy path the shell's clipboard prefetch and
 * the native copy event drive). The worker must not trap (no crash
 * overlay, no recovery), and the clipboard holds the document's text. */

/** Install a recorder for the crash overlay (`.nge-trap`) BEFORE anything can
 *  trap, so a trap that recovers quickly is still seen. */
async function watchForTraps(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        w.__sawTrapOverlay = false;
        new MutationObserver(() => {
            if (document.querySelector('.nge-trap')) w.__sawTrapOverlay = true;
        }).observe(document.body, { childList: true, subtree: true });
    });
}

/** Build the document, snapshot it, patch the span and recover with it. The
 *  result is `'ok'` or what went wrong (a trap rejects the dispatch), and the
 *  `RECOVERED` reply's `bounds_repaired`. */
async function recoverWithSpanInsideACharacter(
    page: Page,
): Promise<{ status: string; repaired: number }> {
    return page.evaluate(async () => {
        const dispatch = (cmd: unknown): Promise<any> => (window as any).__dispatch(cmd);
        const pos = (idx: number, offset: number) => ({
            path: { steps: [{ kind: 'BLOCK', idx }] },
            offset,
        });
        await dispatch({ type: 'SELECT_ALL' });
        await dispatch({ type: 'PASTE_PLAIN', text: 'first\naéb\nlast' });
        await dispatch({
            type: 'APPLY_FORMATTING',
            range: { start: pos(1, 0), end: pos(1, 3) },
            attrs: { bold: true },
        });
        const failed = (status: string) => ({ status, repaired: -1 });
        const snap = await dispatch({ type: 'SNAPSHOT', seq: undefined });
        if (snap.type !== 'SNAPSHOT') return failed(`snapshot: ${snap.type}`);
        const bytes: Uint8Array = new Uint8Array(snap.bytes);
        /* fixstr "start", fixint 0, fixstr "end", fixint 3 */
        const needle = [0xa5, 0x73, 0x74, 0x61, 0x72, 0x74, 0x00, 0xa3, 0x65, 0x6e, 0x64, 0x03];
        let patched = 0;
        for (let i = 0; i + needle.length <= bytes.length; i++) {
            if (needle.every((b, k) => bytes[i + k] === b)) {
                bytes[i + needle.length - 1] = 0x02;
                patched++;
            }
        }
        if (patched === 0) return failed('no {start: 0, end: 3} span in the snapshot');
        try {
            const rec = await dispatch({
                type: 'RECOVER',
                snapshot: bytes,
                log_tail: [],
                renderer_downgrade: undefined,
                package: undefined,
            });
            if (rec.type !== 'RECOVERED') {
                return failed(`recover: ${rec.type} ${rec.message ?? ''}`);
            }
            /* The recovered engine paints and keeps answering. */
            const pong = await dispatch({ type: 'PING' });
            return {
                status: pong.type === 'PONG' ? 'ok' : `ping: ${pong.type}`,
                repaired: rec.bounds_repaired as number,
            };
        } catch (e) {
            return failed(`the engine trapped: ${String(e)}`);
        }
    });
}

test('a restored span inside a character is repaired: the document paints and copies (#686)', async ({
    page,
    context,
}) => {
    test.setTimeout(60_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await boot(page);
    await watchForTraps(page);

    const recovered = await recoverWithSpanInsideACharacter(page);
    expect(recovered.status).toBe('ok');

    /* Real input: select everything and copy through the hidden textarea. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Control+C');
    await expect
        .poll(() => page.evaluate(() => navigator.clipboard.readText()), { timeout: 10_000 })
        .toBe('first\naéb\nlast');

    /* The worker never trapped: no crash overlay, no recovery, and it still
       answers. The repaired span is the bold `a` (the half `é` is gone). */
    expect(await page.evaluate(() => (window as any).__sawTrapOverlay)).toBe(false);
    expect(await page.evaluate(() => (window as any).__recovered ?? false)).toBe(false);
    const html = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({
            type: 'GET_SELECTION_AS_CLIPBOARD',
            include_docx: false,
        });
        return evt.type === 'CLIPBOARD_PAYLOAD' ? (evt.html as string) : `<${evt.type}>`;
    });
    expect(html).toContain('<b>a</b>');
    expect(html).toContain('éb');
    /* ... and the recovery reported the repair (the user's notice). */
    expect(recovered.repaired).toBe(1);
});
