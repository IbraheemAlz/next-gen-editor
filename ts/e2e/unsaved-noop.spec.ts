import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';

/* Issue #742 - an accepted command that changed nothing must not mark the
 * document unsaved.
 *
 * The #388 fold used to read `CommandMeta.mutates_doc` ("this command MAY
 * change the document"): Bold on a collapsed caret, Undo with no history and
 * Backspace at the start of the document are all accepted by the engine and
 * all change nothing, yet each raised the `beforeunload` prompt and made the
 * next boot offer the session back. It now reads the engine's own answer -
 * the worker reports whether `Engine::document_mutation_seq` moved across
 * the command (`documentChanged` on the reply) - folded by the same pure
 * rule in the worker (the log's `clean` marker) and in `EngineClient`
 * (`hasUnsavedChanges`, the guard's question).
 *
 * The same walk found that File -> Save (and Ctrl+S) never cleaned the
 * document at all: they dispatch `SAVE_DOCUMENT { format: 'docx' }`, which
 * the fold ignored (only `SAVE_DOCX`, which the UI never sends, counted).
 * `unsaved-session.spec.ts` saves with `__dispatch(SAVE_DOCX)`, so it never
 * saw it. Everything here goes through the REAL UI: a pointer click on the
 * page, keys on the hidden textarea, the toolbar's Bold button, the File
 * menu's Save (a real download) and a real reload. `__engineClient` is read
 * only to OBSERVE (`hasUnsavedChanges`, the reply log).
 *
 * Issue #783 - formatting that sets what is already there is a no-op too:
 * Align start on a paragraph that already is start-aligned used to push an
 * undo step (and move the engine's revision) for an identical document. The
 * engine now answers it without one (`try_*` + `UndoStack::push_if_changed`),
 * so the fold sees no change. The FIRST Align start on a fresh paragraph is
 * still an edit: it records the alignment as the paragraph's own (direct)
 * formatting, which the next save writes (`<w:jc>`). */

const BANNER = '.nge-recovery-banner[data-kinds~="previous-session"]';
const INPUT = 'textarea[data-nge-hidden-input]';
const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/simple_text.docx', import.meta.url),
);

/** The persisted clean marker (same reader as `unsaved-session.spec.ts`). */
async function cleanMarker(page: Page, dbName = 'engine-log'): Promise<boolean | null> {
    return page.evaluate(
        (name) =>
            new Promise<boolean | null>((resolve, reject) => {
                const open = indexedDB.open(name);
                open.onerror = () => reject(open.error);
                open.onsuccess = () => {
                    const db = open.result;
                    const req = db.transaction('meta', 'readonly').objectStore('meta').get('clean');
                    req.onsuccess = () => {
                        db.close();
                        const row = req.result as { clean?: boolean } | undefined;
                        resolve(typeof row?.clean === 'boolean' ? row.clean : null);
                    };
                    req.onerror = () => reject(req.error);
                };
            }),
        dbName,
    );
}

async function logDbOf(page: Page): Promise<string> {
    return page.evaluate(
        () => (JSON.parse(sessionStorage.getItem('nge.tab') ?? '{}') as { db?: string }).db ?? '',
    );
}

/** `beforeunload` dialogs are accepted (leave); every dialog type is logged. */
function watchDialogs(page: Page): string[] {
    const seen: string[] = [];
    page.on('dialog', (d) => {
        seen.push(d.type());
        void d.accept();
    });
    return seen;
}

/** The unload guard's own question, read live off the client. */
async function hasUnsaved(page: Page): Promise<boolean> {
    return page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges === true);
}

/** Log every `(command -> reply)` pair the client sees from now on, so a
 *  spec can prove the engine ACCEPTED a command it expects to change nothing
 *  (a refused one proves nothing). */
async function recordReplies(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        w.__replies = [] as string[];
        w.__engineClient.onCommandReply((cmd: { type: string }, evt: { type: string }) =>
            w.__replies.push(`${cmd.type}->${evt.type}`),
        );
    });
}

async function replies(page: Page): Promise<string[]> {
    return page.evaluate(() => (window as any).__replies as string[]);
}

/** Every recorded reply to `command` was accepted (not an `ERROR`), and
 *  there was at least one. */
async function expectAccepted(page: Page, command: string): Promise<void> {
    const mine = (await replies(page)).filter((r) => r.startsWith(`${command}->`));
    expect(mine.length, `${command} reached the engine`).toBeGreaterThan(0);
    expect(mine.filter((r) => r.endsWith('->ERROR')), `${command} was accepted`).toEqual([]);
}

async function clickPage(page: Page): Promise<void> {
    await page.locator('.editor-page').first().click({ position: { x: 40, y: 40 } });
}

/** The three no-ops a user reaches by accident, through the real UI:
 *  Ctrl+Z with nothing to undo, Backspace at the very start of the document,
 *  and Bold on a collapsed caret (arms the next typed text, edits nothing).
 *  `withUndo: false` after edits exist - Ctrl+Z would then be a real step. */
async function doNothingThroughTheUi(page: Page, withUndo: boolean): Promise<void> {
    await clickPage(page);
    if (withUndo) await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Backspace');
    await page.locator('.nge-tfmt__btn--bold').click();
    await settle(page);
}

async function typeSomething(page: Page, text: string): Promise<void> {
    await clickPage(page);
    await page.keyboard.type(text);
    await expect.poll(() => documentText(page)).toContain(text);
    /* Dirty on the client at once; the log's marker is journaled off the
       critical path. */
    expect(await hasUnsaved(page)).toBe(true);
    await expect.poll(async () => cleanMarker(page, await logDbOf(page))).toBe(false);
}

/** File -> Save, through the real menu; resolves once the download landed
 *  and the worker's marker followed. */
async function saveThroughFileMenu(page: Page): Promise<void> {
    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    await (await download).path();
    await expect.poll(() => hasUnsaved(page)).toBe(false);
    await expect.poll(async () => cleanMarker(page, await logDbOf(page))).toBe(true);
}

async function reloaded(page: Page): Promise<void> {
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await expect(page.locator('.nge-shell')).toBeVisible();
}

/** Let the worker's off-critical-path marker write land (a no-op test must
 *  not pass merely because a `false` marker is still in flight). */
async function letMarkerSettle(page: Page): Promise<void> {
    await page.evaluate(() => new Promise<void>((resolve) => setTimeout(resolve, 400)));
}

test('commands the engine accepts but that change nothing leave a fresh document clean', async ({
    page,
}) => {
    test.setTimeout(90_000);
    const dialogs = watchDialogs(page);
    await boot(page);
    await recordReplies(page);
    expect(await hasUnsaved(page)).toBe(false);

    await doNothingThroughTheUi(page, true);

    /* The premise: the engine really answered all three, none refused. */
    await expectAccepted(page, 'UNDO');
    await expectAccepted(page, 'DELETE_AT_CARET');
    await expectAccepted(page, 'TOGGLE_FORMATTING');

    expect(await hasUnsaved(page)).toBe(false);
    await letMarkerSettle(page);
    expect(await cleanMarker(page)).toBe(true);

    /* A reload: no prompt, nothing offered back. */
    await reloaded(page);
    expect(dialogs, 'no unsaved-changes prompt').not.toContain('beforeunload');
    await expect(page.locator(BANNER)).toHaveCount(0);
});

test('save through the File menu, do nothing, reload: no prompt and no banner; type: both', async ({
    page,
}) => {
    test.setTimeout(120_000);
    const dialogs = watchDialogs(page);
    await boot(page);
    await recordReplies(page);

    await typeSomething(page, 'kept on disk');
    await saveThroughFileMenu(page);

    /* After the save: the same accidental no-ops. */
    await doNothingThroughTheUi(page, false);
    await expectAccepted(page, 'DELETE_AT_CARET');
    await expectAccepted(page, 'TOGGLE_FORMATTING');
    expect(await hasUnsaved(page)).toBe(false);
    await letMarkerSettle(page);
    expect(await cleanMarker(page, await logDbOf(page))).toBe(true);

    await reloaded(page);
    expect(dialogs, 'a saved, untouched document does not prompt').not.toContain('beforeunload');
    await expect(page.locator(BANNER)).toHaveCount(0);

    /* A real edit afterwards is still caught, by the guard and by the next
       boot's offer. */
    await typeSomething(page, 'typed after the reload');
    await reloaded(page);
    expect(dialogs, 'an edited document prompts').toContain('beforeunload');
    await expect(page.locator(BANNER)).toBeVisible();
});

test('a document opened from a file is clean until a real edit', async ({ page }) => {
    test.setTimeout(90_000);
    watchDialogs(page);
    await boot(page);
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'simple_text.docx',
        mimeType: DOCX,
        buffer: readFileSync(FIXTURE),
    });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).not.toBe('');
    await recordReplies(page);
    expect(await hasUnsaved(page)).toBe(false);

    await doNothingThroughTheUi(page, true);
    await expectAccepted(page, 'UNDO');
    await expectAccepted(page, 'DELETE_AT_CARET');
    await expectAccepted(page, 'TOGGLE_FORMATTING');
    expect(await hasUnsaved(page)).toBe(false);
    await letMarkerSettle(page);
    expect(await cleanMarker(page, await logDbOf(page))).toBe(true);

    /* One real keystroke is an edit. */
    await page.locator(INPUT).focus();
    await page.keyboard.type('x');
    await expect.poll(() => hasUnsaved(page)).toBe(true);
    await expect.poll(async () => cleanMarker(page, await logDbOf(page))).toBe(false);
});

test('undoing back to the saved text stays unsaved (the revision moved)', async ({ page }) => {
    /* Decision recorded in `clean-state.ts`: the engine keeps no content
       hash, so "clean" means no accepted command moved its revision since
       the last save / open; an Undo does move it. */
    test.setTimeout(90_000);
    watchDialogs(page);
    await boot(page);
    await typeSomething(page, 'first');
    await saveThroughFileMenu(page);

    await typeSomething(page, 'second');
    for (let i = 0; i < 20 && (await documentText(page)).includes('second'); i++) {
        await page.keyboard.press('Control+z');
        await settle(page);
    }
    expect(await documentText(page)).not.toContain('second');
    expect(await documentText(page)).toContain('first');
    expect(await hasUnsaved(page)).toBe(true);
});

test('flipping Track Changes is a saved change even though it is no history step', async ({
    page,
}) => {
    /* The review switch is written by a save (`<w:trackRevisions/>`) but is
       engine state outside the undo stack: the engine moves its revision
       counter itself on a real flip (`do_toggle_track_changes`), or the
       fold - which no longer looks at the command's class - would let a
       toggled setting vanish without a prompt. */
    test.setTimeout(90_000);
    watchDialogs(page);
    await boot(page);
    const track = await ribbonTool(page, 'Review', 'Track changes');
    await expect(track).toBeEnabled();
    expect(await hasUnsaved(page)).toBe(false);

    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(() => hasUnsaved(page)).toBe(true);
    await expect.poll(async () => cleanMarker(page, await logDbOf(page))).toBe(false);

    await saveThroughFileMenu(page);
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'false');
    await expect.poll(() => hasUnsaved(page)).toBe(true);
});

test('Align start on a start-aligned paragraph changes nothing: no prompt, no banner (#783)', async ({
    page,
}) => {
    test.setTimeout(120_000);
    const dialogs = watchDialogs(page);
    await boot(page);
    await recordReplies(page);
    const alignStart = page.locator('.nge-align button[aria-label="Align start"]');

    /* The paragraph gets its own start alignment - a real edit - and the
       document is saved with it. */
    await typeSomething(page, 'left aligned');
    await alignStart.click();
    await expect(alignStart).toHaveAttribute('aria-pressed', 'true');
    await saveThroughFileMenu(page);

    /* Align start again, through the toolbar, on the start-aligned
       paragraph: accepted, and nothing changed. */
    const before = (await replies(page)).length;
    await clickPage(page);
    await alignStart.click();
    await settle(page);
    const mine = (await replies(page)).slice(before).filter((r) => r.startsWith('SET_PARAGRAPH_ALIGN->'));
    expect(mine, 'the engine answered the click').toEqual(['SET_PARAGRAPH_ALIGN->SELECTION_CHANGED']);
    await expect(alignStart).toHaveAttribute('aria-pressed', 'true');
    expect(await hasUnsaved(page)).toBe(false);
    await letMarkerSettle(page);
    expect(await cleanMarker(page, await logDbOf(page))).toBe(true);

    await reloaded(page);
    expect(dialogs, 'no unsaved-changes prompt').not.toContain('beforeunload');
    await expect(page.locator(BANNER)).toHaveCount(0);
});
